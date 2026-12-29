mod actions;
mod ai;
mod catalog;
mod collect;
mod config;
mod disk;
mod gpu;
mod group;
mod names;
mod sensors;
mod setup;
mod sockets;
mod text;
mod ui;
mod update;

use actions::Me;
use ai::{Cache, Diagnosis, Explainer, Owner, Request, Subject};
use config::{Config, Update};
use group::{BUSY_DISK, BUSY_NET};
use names::{Label, LocalNames};
use ratatui::crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind, MouseEventKind};
use ratatui::crossterm::execute;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{IsTerminal, Write as _, stdin, stdout};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use text::{Text, fill, system_language};
use ui::{Action, Reading, Theme, Ui};
use update::{News, Version, Way};

const HELP: &str = "\
telltop shows what weighs on this computer, by program and in plain language.

Usage: telltop [option]

  --once         print the list once and exit
  --show-prompt  print exactly what would be sent to the AI, without sending it
  --update       install the newest version, if this is not it
  --version      print the version
  --help         print this text
";

const PORTS_EVERY: Duration = Duration::from_secs(30);

enum Msg {
    Input(Event),
    Reading(Arc<Reading>),
    /// True when they replace what the screen has, instead of adding to it.
    Labels(HashMap<String, Label>, bool),
    /// By app id.
    Ports(HashMap<String, Vec<u16>>),
    Notice(String),
    Diagnosis(u64, Result<Diagnosis, String>),
    /// About a new version of telltop.
    News(News),
}

/// Work for the names thread.
enum Task {
    /// True when the user is waiting to see who listens on a port.
    Look(Arc<Reading>, bool),
    /// With the number of the settings it was asked under.
    Answer(u64, Vec<Subject>, Result<HashMap<String, Label>, String>),
}

/// Work for the thread that reads the machine.
enum Look {
    Soon,
    Every(Duration),
}

/// The configuration, and what follows from it.
#[derive(Clone, PartialEq)]
struct Setup {
    config: Config,
    language: String,
    cache_dir: PathBuf,
}

impl Setup {
    fn new(config: Config) -> Self {
        Self { language: config.language(), config, cache_dir: user_dir("XDG_CACHE_HOME", ".cache") }
    }
    fn ask(&self, prompt: &str, schema: &serde_json::Value) -> Result<serde_json::Value, String> {
        // Its own folder, away from any project.
        ai::ask(
            &self.config.connection(),
            &self.cache_dir.join("ai"),
            &Request { prompt, schema, language: &self.language },
        )
    }
    fn text(&self) -> &'static Text {
        Text::of(&self.language)
    }
    fn explainer(&self) -> Explainer {
        Explainer::new(Cache::open(self.cache_dir.join("apps.json"), &self.language))
    }
}

fn main() -> ExitCode {
    let option = std::env::args().nth(1);
    match option.as_deref() {
        None | Some("--once" | "--show-prompt") => {}
        Some("--help" | "-h") => {
            print(&format!("{HELP}\nConfiguration: {}\n", config_file().display()));
            return ExitCode::SUCCESS;
        }
        Some("--version" | "-V") => {
            print(concat!("telltop ", env!("CARGO_PKG_VERSION"), "\n"));
            return ExitCode::SUCCESS;
        }
        Some("--update") => {
            // Also with a configuration that this version cannot read, because a newer one may.
            let config = config::load(&config_file()).ok().flatten().unwrap_or_default();
            return update_now(Setup::new(config).text());
        }
        Some(other) => return fail(&format!("unknown option {other}. See: telltop --help")),
    }
    let terminal = stdout().is_terminal() && stdin().is_terminal();
    if option.is_none() && !terminal {
        return fail("this needs a terminal. For plain text use: telltop --once");
    }
    let config = match config::load(&config_file()) {
        Ok(Some(config)) => config,
        Ok(None) if option.is_none() => match first_start() {
            Ok(config) => config,
            Err(error) => return fail(&error),
        },
        Ok(None) => Config::default(),
        Err(error) => return fail(&error),
    };
    let setup = Setup::new(config);
    match option.as_deref() {
        Some("--once") => once(&setup),
        Some(_) => show_prompt(&setup),
        None => return screen(setup),
    }
    ExitCode::SUCCESS
}

fn fail(error: &str) -> ExitCode {
    eprintln!("telltop: {error}");
    ExitCode::FAILURE
}

/// `telltop --once | head` closes the pipe early, which is not an error.
fn print(text: &str) {
    _ = stdout().write_all(text.as_bytes());
}

fn user_dir(variable: &str, default: &str) -> PathBuf {
    let set = std::env::var_os(variable).filter(|dir| !dir.is_empty()).map(PathBuf::from);
    set.unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(default)).join("telltop")
}

fn config_file() -> PathBuf {
    user_dir("XDG_CONFIG_HOME", ".config").join("config.toml")
}

/// Asks once for the language and the AI.
fn first_start() -> Result<Config, String> {
    let (mut input, mut output) = (stdin().lock(), stdout());
    let config = setup::ask(&mut input, &mut output, &system_language(), config::installed);
    let config = config.map_err(|e| e.to_string())?;
    config::save(&config_file(), &Config::default(), &config)?;
    Ok(config)
}

fn screen(setup: Setup) -> ExitCode {
    let mut terminal = ratatui::init();
    // ratatui restores the screen on a panic, and the mouse has to go back too.
    let restore = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        _ = execute!(stdout(), DisableMouseCapture);
        restore(info);
    }));
    _ = execute!(stdout(), EnableMouseCapture);
    let result = run(&mut terminal, setup);
    _ = execute!(stdout(), DisableMouseCapture);
    ratatui::restore();
    match result {
        Ok(None) => ExitCode::SUCCESS,
        // Only comes back when it fails.
        Ok(Some(file)) => fail(&Command::new(file).exec().to_string()),
        Err(error) => fail(&error.to_string()),
    }
}

/// Gives the file to start again, when a new version took its place.
fn run(terminal: &mut ratatui::DefaultTerminal, setup: Setup) -> std::io::Result<Option<PathBuf>> {
    let (tx, rx) = channel();
    // Room for one: while the names thread is busy, newer readings replace nothing and pile up nowhere.
    let (to_names, names_rx) = sync_channel(1);
    let (input, readings, labels, to_self) = (tx.clone(), tx.clone(), tx.clone(), to_names.clone());
    thread::spawn(move || read_input(&input));
    let (look, looks) = channel();
    let refresh = setup.config.refresh();
    thread::spawn(move || read_machine(&readings, &looks, refresh));
    // The names thread may be busy for seconds, so it picks up new options by itself instead of being told.
    let current = Arc::new(Mutex::new(setup.clone()));
    let for_names = current.clone();
    thread::spawn(move || find_names(&names_rx, &to_self, &labels, &for_names));
    let news = tx.clone();
    let for_news = setup.clone();
    let mut ui = Ui::new(Me { pid: std::process::id() as i32, uid: rustix::process::getuid().as_raw() }, setup.config);
    let way = ui.way.clone();
    thread::spawn(move || look_for_news(&for_news, &way, &news));
    loop {
        // Every time, because the options show a theme before it is saved.
        let theme = Theme::named(&ui.config.theme);
        terminal.draw(|frame| ui::draw(frame, &mut ui, &theme))?;
        // Take everything that is waiting, so that a burst of input costs one frame.
        let Ok(first) = rx.recv() else { return Ok(None) };
        for msg in std::iter::once(first).chain(rx.try_iter()) {
            let now = Instant::now();
            let action = match msg {
                Msg::Input(Event::Key(key)) if key.kind != KeyEventKind::Release => ui.key(key, now),
                Msg::Input(Event::Mouse(mouse)) => ui.mouse(mouse, now),
                Msg::Input(_) => Action::None,
                Msg::Reading(reading) => {
                    _ = to_names.try_send(Task::Look(reading.clone(), ui.asks_for_ports()));
                    ui.update(reading, now);
                    Action::None
                }
                Msg::Labels(labels, all) => {
                    if all {
                        ui.labels.clear();
                    }
                    ui.labels.extend(labels);
                    Action::None
                }
                Msg::Ports(ports) => {
                    ui.listening(ports, now);
                    Action::None
                }
                Msg::Notice(text) => {
                    ui.notify(text, now);
                    Action::None
                }
                Msg::Diagnosis(id, answer) => {
                    ui.diagnosed(id, answer);
                    Action::None
                }
                Msg::News(news) => {
                    ui.news(news, now);
                    Action::None
                }
            };
            match action {
                Action::None => {}
                Action::Quit => return Ok(None),
                Action::Reopen(file) => {
                    // The options may be open behind the dialog, with something that was not saved yet.
                    let before = &current.lock().unwrap().config;
                    if *before != ui.config {
                        _ = config::save(&config_file(), before, &ui.config);
                    }
                    return Ok(Some(file));
                }
                Action::AskGithub => {
                    let (text, tx) = (ui.text, tx.clone());
                    thread::spawn(move || tx.send(Msg::News(ask_github(text))));
                }
                Action::Install(version, folder) => {
                    let (text, tx) = (ui.text, tx.clone());
                    thread::spawn(move || tx.send(Msg::News(update::install(version, &folder, text))));
                }
                Action::Signal { targets, force } => {
                    ui.signalled(actions::signal(&targets, force, ui.text), now);
                    _ = look.send(Look::Soon);
                }
                Action::Diagnose(id) => diagnose(id, &ui, &tx),
                Action::Ports => _ = to_names.try_send(Task::Look(ui.reading.clone(), true)),
                Action::Save(before) => {
                    ui.saved(config::save(&config_file(), &before, &ui.config), now);
                    *current.lock().unwrap() = Setup::new(ui.config.clone());
                    _ = look.send(Look::Every(ui.config.refresh()));
                }
            }
        }
    }
}

/// `telltop --update`. Successful when this is the newest version, or when that one took its place.
fn update_now(text: &Text) -> ExitCode {
    let mut news = ask_github(text);
    let way = Way::here();
    if let (News::Out(version), Way::Itself(folder)) = (&news, &way) {
        print(&format!("{}\n", News::Installing(*version).words(text)));
        news = update::install(*version, folder, text);
    }
    let words = news.words(text);
    match news {
        News::Failed(_) => fail(&words),
        News::Out(_) => {
            let (sentence, what) = way.advice(text).unwrap_or_default();
            print(&format!("{words}\n{sentence}\n  {what}\n"));
            ExitCode::FAILURE
        }
        _ => {
            print(&format!("{words}\n"));
            ExitCode::SUCCESS
        }
    }
}

/// Because the user asked.
fn ask_github(text: &Text) -> News {
    match update::newest(text) {
        Ok(version) if version > Version::this() => News::Out(version),
        Ok(_) => News::Newest,
        Err(why) => News::Failed(why),
    }
}

/// Once a day, as the options say.
fn look_for_news(setup: &Setup, way: &Way, tx: &Sender<Msg>) {
    if setup.config.update == Update::Off {
        return;
    }
    let found = update::once_a_day(&setup.cache_dir.join("version"), || update::newest(setup.text()));
    let Some((version, new)) = found else { return };
    let news = match (setup.config.update, way) {
        (Update::Install, Way::Itself(folder)) => update::install(version, folder, setup.text()),
        _ if new => News::Out(version),
        _ => return,
    };
    _ = tx.send(Msg::News(news));
}

fn read_input(tx: &Sender<Msg>) {
    while let Ok(event) = event::read() {
        // Mouse capture reports every movement. Only clicks and the wheel matter.
        if matches!(&event, Event::Mouse(m) if matches!(m.kind, MouseEventKind::Moved | MouseEventKind::Drag(_))) {
            continue;
        }
        if tx.send(Msg::Input(event)).is_err() {
            return;
        }
    }
}

/// Reads every `refresh`, or shortly after a message on `looks`, so that a closed program leaves the list at once.
fn read_machine(tx: &Sender<Msg>, looks: &Receiver<Look>, mut refresh: Duration) {
    let mut collector = collect::Collector::new();
    collector.sample();
    // CPU use needs two readings. A short first wait fills the screen sooner.
    let mut wait = Duration::from_millis(400);
    loop {
        match looks.recv_timeout(wait) {
            // Time for the program to end.
            Ok(Look::Soon) => thread::sleep(Duration::from_millis(300)),
            Ok(Look::Every(time)) => refresh = time,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        wait = refresh;
        if tx.send(Msg::Reading(Arc::new(read(&mut collector)))).is_err() {
            return;
        }
    }
}

fn read(collector: &mut collect::Collector) -> Reading {
    let snapshot = collector.sample();
    let apps = group::group(&snapshot.procs, &snapshot.cgroups);
    Reading { snapshot, apps }
}

/// Local names first, and what the AI says about them as it arrives. Also who listens on which port, because that takes a
/// command too.
fn find_names(rx: &Receiver<Task>, to_self: &SyncSender<Task>, tx: &Sender<Msg>, current: &Mutex<Setup>) {
    let owner = Owner::of_this_machine();
    let mut setup = current.lock().unwrap().clone();
    let mut version = 0;
    let mut names = LocalNames::load(&setup.language);
    let mut explainer = setup.explainer();
    let mut sent: HashMap<String, Label> = HashMap::new();
    let mut latest = None;
    let (mut ports, mut next_ports) = (HashMap::new(), Instant::now());
    while let Ok(task) = rx.recv() {
        let now = Instant::now();
        let new = current.lock().unwrap().clone();
        let changed = (&new.language, new.config.connection()) != (&setup.language, setup.config.connection());
        setup = new;
        if changed {
            // Start over: other names, and answers still on their way belong to the old options.
            version += 1;
            names = LocalNames::load(&setup.language);
            explainer = setup.explainer();
            sent.clear();
        }
        match task {
            Task::Look(reading, waiting) => {
                names.learn(&reading.apps);
                if waiting || now >= next_ports {
                    let start = Instant::now();
                    let found = sockets::ports(&reading, &names.ports);
                    // At most 1% of the time, also on a machine where it takes long.
                    next_ports = Instant::now() + PORTS_EVERY.max(100 * start.elapsed());
                    if found != ports {
                        ports = found.clone();
                        _ = tx.send(Msg::Ports(found));
                    }
                }
                latest = Some(reading);
            }
            Task::Answer(asked, batch, answer) if asked == version => {
                if let Some(error) = explainer.answered(&batch, answer, now, setup.text()) {
                    _ = tx.send(Msg::Notice(format!("{}: {error}", setup.text().ai)));
                }
            }
            Task::Answer(..) => {}
        }
        if changed && let Some(reading) = &latest {
            names.learn(&reading.apps);
        }
        let Some(reading) = &latest else { continue };
        let subjects = if setup.config.ai() {
            ai::subjects(reading, |id| names.image(id), |app| names.explains(app), &owner)
        } else {
            Vec::new()
        };
        let mut labels = explainer.labels(reading, &names, &subjects);
        labels.values_mut().for_each(|l| {
            *l = Label { name: ui::clean(&l.name), what: ui::clean(&l.what), on_close: ui::clean(&l.on_close) }
        });
        // Only news, because every message costs a redraw.
        labels.retain(|key, label| sent.get(key) != Some(label));
        if !labels.is_empty() {
            sent.extend(labels.clone());
            if tx.send(Msg::Labels(labels, changed)).is_err() {
                return;
            }
        }
        let mut asking = 0;
        loop {
            let batch = explainer.next(&subjects, now);
            if batch.is_empty() {
                break;
            }
            asking += batch.len();
            let (setup, to_self) = (setup.clone(), to_self.clone());
            thread::spawn(move || {
                let answer = setup.ask(&ai::explain_prompt(&batch, &setup.language), &ai::explain_schema());
                let labels = answer.and_then(|answer| {
                    ai::read_explanations(&answer, &batch).ok_or_else(|| setup.text().unreadable.to_string())
                });
                _ = to_self.send(Task::Answer(version, batch, labels));
            });
        }
        if asking > 0 {
            let text = if asking == 1 { setup.text().asking_one } else { setup.text().asking_many };
            _ = tx.send(Msg::Notice(fill(text, &[&asking.to_string()])));
        }
    }
}

fn diagnose(id: u64, ui: &Ui, tx: &Sender<Msg>) {
    let setup = Setup::new(ui.config.clone());
    let (prompt, ids) = ai::diagnose_prompt(&ui.reading, &ui.labels, &Owner::of_this_machine(), &setup.language);
    let tx = tx.clone();
    thread::spawn(move || {
        let answer = setup
            .ask(&prompt, &ai::diagnose_schema())
            .and_then(|answer| ai::read_diagnosis(&answer, &ids).ok_or_else(|| setup.text().unreadable.to_string()));
        _ = tx.send(Msg::Diagnosis(id, answer));
    });
}

/// One reading with everything already known about it, without asking the AI.
fn look_once(setup: &Setup) -> (Reading, HashMap<String, Label>, Vec<Subject>) {
    let mut collector = collect::Collector::new();
    collector.sample();
    // Names take about as long as the wait for the second reading.
    let names = thread::spawn({
        let language = setup.language.clone();
        move || LocalNames::load(&language)
    });
    thread::sleep(Duration::from_secs(1));
    let mut reading = read(&mut collector);
    let s = &reading.snapshot;
    if s.net >= BUSY_NET || s.disk >= BUSY_DISK || s.disk_is_slow() {
        // Who uses these takes one more reading, because they are only followed while they are busy.
        thread::sleep(Duration::from_secs(1));
        reading = read(&mut collector);
    }
    let mut names = names.join().expect("reading menu entries does not panic");
    names.learn(&reading.apps);
    let subjects = ai::subjects(&reading, |id| names.image(id), |app| names.explains(app), &Owner::of_this_machine());
    let known: &[Subject] = if setup.config.ai() { &subjects } else { &[] };
    let labels = setup.explainer().labels(&reading, &names, known);
    (reading, labels, subjects)
}

/// Prints the list once and exits, for scripts and for a quick look.
fn once(setup: &Setup) {
    let (reading, labels, _) = look_once(setup);
    let mut out = String::new();
    let text = setup.text();
    let said = ui::headline(&reading, |app| ui::clean(&labels[&app.id].name), text);
    _ = writeln!(out, "{said}\n");
    let Reading { apps, snapshot } = reading;
    let gb = |bytes: u64| format!("{:.1}", bytes as f64 / (1u64 << 30) as f64);
    let memory = fill(text.of_gb, &[&gb(snapshot.mem_used), &gb(snapshot.mem_total)]);
    let processes = ui::processes(snapshot.procs.len(), text);
    _ = writeln!(out, "CPU {:.1}%  {} {memory}  {processes}\n", snapshot.cpu, text.memory);
    _ = writeln!(out, "{:<28} {:>9} {:>6} {:>5}  {}", text.app, text.memory, "CPU", "PROCS", text.what);
    for app in &apps {
        let label = &labels[&app.id];
        let (name, what) = (ui::fit(&ui::clean(&label.name), 28), ui::clean(&label.what));
        _ = writeln!(out, "{name:<28} {:>9} {:>5.1}% {:>5}  {what}", ui::size(app.mem), app.cpu, app.pids.len());
    }
    print(&out);
}

fn show_prompt(setup: &Setup) {
    let (reading, labels, subjects) = look_once(setup);
    let mut out = String::from(if setup.config.ai() {
        "# Programs already explained are not sent again.\n"
    } else {
        "# AI is off, so nothing is sent. With a provider configured, it would be this.\n"
    });
    _ = writeln!(out, "\n# Instructions in every request\n\n{}", ai::SYSTEM);
    let batches: Vec<_> = subjects.chunks(ai::BATCH).collect();
    for (i, batch) in batches.iter().enumerate() {
        _ = writeln!(
            out,
            "\n# To explain programs, {} of {}\n\n{}",
            i + 1,
            batches.len(),
            ai::explain_prompt(batch, &setup.language)
        );
    }
    let (prompt, _) = ai::diagnose_prompt(&reading, &labels, &Owner::of_this_machine(), &setup.language);
    _ = writeln!(out, "\n# When you press a\n\n{prompt}");
    print(&out);
}
