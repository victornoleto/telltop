mod actions;
mod ai;
mod collect;
mod config;
mod group;
mod names;
mod setup;
mod ui;

use actions::Me;
use ai::{Cache, Diagnosis, Explainer, Owner, Request, Subject};
use config::{Config, Provider};
use names::{Label, LocalNames};
use ratatui::crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind, MouseEventKind};
use ratatui::crossterm::execute;
use setup::Choice;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{IsTerminal, Write as _, stdin, stdout};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::thread;
use std::time::{Duration, Instant};
use ui::{Action, Reading, Theme, Ui};

const HELP: &str = "\
telltop shows what weighs on this computer, by program and in plain language.

Usage: telltop [option]

  --once         print the list once and exit
  --show-prompt  print exactly what would be sent to the AI, without sending it
  --version      print the version
  --help         print this text
";

enum Msg {
    Input(Event),
    Reading(Arc<Reading>),
    Labels(HashMap<String, Label>),
    Notice(String),
    Diagnosis(u64, Result<Diagnosis, String>),
}

/// Work for the names thread.
enum Task {
    Look(Arc<Reading>),
    Answer(Vec<Subject>, Result<HashMap<String, Label>, String>),
}

/// The configuration, and what follows from it.
#[derive(Clone)]
struct Setup {
    config: Config,
    language: String,
    cache_dir: PathBuf,
}

impl Setup {
    fn ask(&self, prompt: &str, schema: &serde_json::Value) -> Result<serde_json::Value, String> {
        // Its own folder, away from any project.
        ai::ask(&self.config.ai, &self.cache_dir.join("ai"), &Request { prompt, schema, language: &self.language })
    }
    fn ai(&self) -> bool {
        self.config.ai.provider != Provider::Off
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
        Some(other) => return fail(&format!("unknown option {other}. See: telltop --help")),
    }
    let terminal = stdout().is_terminal() && stdin().is_terminal();
    if option.is_none() && !terminal {
        return fail("this needs a terminal. For plain text use: telltop --once");
    }
    let config = match config::load(&config_file()) {
        Ok(Some(config)) => config,
        Ok(None) if option.is_none() => match first_start() {
            Ok(Some(config)) => config,
            Ok(None) => return ExitCode::SUCCESS,
            Err(error) => return fail(&error),
        },
        Ok(None) => Config::default(),
        Err(error) => return fail(&error),
    };
    let language = if config.language.is_empty() { system_language() } else { config.language.clone() };
    let setup = Setup { config, language, cache_dir: user_dir("XDG_CACHE_HOME", ".cache") };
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

/// Asks once which AI to use. `None` when the user has to finish the file first.
fn first_start() -> Result<Option<Config>, String> {
    let installed = |tool: &str| {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|dir| dir.join(tool).is_file())
    };
    let (mut input, mut output) = (stdin().lock(), stdout());
    let choice = setup::ask(&mut input, &mut output, installed).map_err(|e| e.to_string())?;
    let mut language = system_language();
    if choice != Choice::Provider(Provider::Off) {
        language = setup::ask_language(&mut input, &mut output, &language).map_err(|e| e.to_string())?;
    }
    let file = config_file();
    let provider = if let Choice::Provider(provider) = choice { provider } else { Provider::Off };
    config::create(&file, provider, &language)?;
    if choice == Choice::EditFile {
        print(&format!(
            "\nSet provider, base_url, model and api_key_env in this file, then start telltop again:\n  {}\n",
            file.display()
        ));
        return Ok(None);
    }
    config::load(&file)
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
    result.map_or_else(|error| fail(&error.to_string()), |()| ExitCode::SUCCESS)
}

fn run(terminal: &mut ratatui::DefaultTerminal, setup: Setup) -> std::io::Result<()> {
    let (tx, rx) = channel();
    // Room for one: while the names thread is busy, newer readings replace nothing and pile up nowhere.
    let (to_names, names_rx) = sync_channel(1);
    let (input, readings, labels, to_self) = (tx.clone(), tx.clone(), tx.clone(), to_names.clone());
    thread::spawn(move || read_input(&input));
    let (look_now, looks) = channel();
    let refresh = setup.config.refresh();
    thread::spawn(move || read_machine(&readings, &looks, refresh));
    let for_names = setup.clone();
    thread::spawn(move || find_names(&names_rx, &to_self, &labels, &for_names));

    let theme = Theme::detect();
    let mut ui = Ui::new(Me { pid: std::process::id() as i32, uid: rustix::process::getuid().as_raw() });
    ui.ai = setup.ai();
    loop {
        terminal.draw(|frame| ui::draw(frame, &mut ui, &theme))?;
        // Take everything that is waiting, so that a burst of input costs one frame.
        let Ok(first) = rx.recv() else { return Ok(()) };
        for msg in std::iter::once(first).chain(rx.try_iter()) {
            let now = Instant::now();
            match msg {
                Msg::Input(Event::Key(key)) if key.kind != KeyEventKind::Release => match ui.key(key, now) {
                    Action::None => {}
                    Action::Quit => return Ok(()),
                    Action::Signal { targets, force } => {
                        ui.signalled(actions::signal(&targets, force), now);
                        _ = look_now.send(());
                    }
                    Action::Diagnose(id) => diagnose(id, &ui, &setup, &tx),
                },
                Msg::Input(Event::Mouse(mouse)) => ui.mouse(mouse, now),
                Msg::Input(_) => {}
                Msg::Reading(reading) => {
                    _ = to_names.try_send(Task::Look(reading.clone()));
                    ui.update(reading, now);
                }
                Msg::Labels(labels) => ui.labels.extend(labels),
                Msg::Notice(text) => ui.notify(text, now),
                Msg::Diagnosis(id, answer) => ui.diagnosed(id, answer),
            }
        }
    }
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
fn read_machine(tx: &Sender<Msg>, looks: &Receiver<()>, refresh: Duration) {
    let mut collector = collect::Collector::new();
    collector.sample();
    // CPU use needs two readings. A short first wait fills the screen sooner.
    let mut wait = Duration::from_millis(400);
    loop {
        match looks.recv_timeout(wait) {
            // Time for the program to end.
            Ok(()) => thread::sleep(Duration::from_millis(300)),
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
    let apps = group::group(&snapshot.procs, &snapshot.cgroup_mem);
    Reading { snapshot, apps }
}

/// Local names first, and what the AI says about them as it arrives.
fn find_names(rx: &Receiver<Task>, to_self: &SyncSender<Task>, tx: &Sender<Msg>, setup: &Setup) {
    let owner = Owner::of_this_machine();
    let mut names = LocalNames::load(&setup.language);
    let mut explainer = setup.explainer();
    let mut sent: HashMap<String, Label> = HashMap::new();
    let mut latest = None;
    while let Ok(task) = rx.recv() {
        let now = Instant::now();
        match task {
            Task::Look(reading) => {
                names.learn(&reading.apps);
                latest = Some(reading);
            }
            Task::Answer(batch, answer) => {
                if let Some(error) = explainer.answered(&batch, answer, now) {
                    _ = tx.send(Msg::Notice(format!("AI: {error}")));
                }
            }
        }
        let Some(reading) = &latest else { continue };
        let subjects = if setup.ai() { ai::subjects(reading, |id| names.image(id), &owner) } else { Vec::new() };
        let mut labels = explainer.labels(reading, &names, &subjects);
        labels.values_mut().for_each(|l| {
            *l = Label { name: ui::clean(&l.name), what: ui::clean(&l.what), on_close: ui::clean(&l.on_close) }
        });
        // Only news, because every message costs a redraw.
        labels.retain(|key, label| sent.get(key) != Some(label));
        if !labels.is_empty() {
            sent.extend(labels.clone());
            if tx.send(Msg::Labels(labels)).is_err() {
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
                let labels = answer.and_then(|answer| ai::read_explanations(&answer, &batch));
                _ = to_self.send(Task::Answer(batch, labels));
            });
        }
        if asking > 0 {
            _ = tx.send(Msg::Notice(format!(
                "Asking the AI about {asking} {}…",
                if asking == 1 { "program" } else { "programs" }
            )));
        }
    }
}

fn diagnose(id: u64, ui: &Ui, setup: &Setup, tx: &Sender<Msg>) {
    let (prompt, ids) = ai::diagnose_prompt(&ui.reading, &ui.labels, &Owner::of_this_machine(), &setup.language);
    let (setup, tx) = (setup.clone(), tx.clone());
    thread::spawn(move || {
        let answer = setup.ask(&prompt, &ai::diagnose_schema()).and_then(|answer| ai::read_diagnosis(&answer, &ids));
        _ = tx.send(Msg::Diagnosis(id, answer));
    });
}

/// `pt_BR.UTF-8` gives `pt-BR`.
fn system_language() -> String {
    let set = |key| std::env::var(key).ok().filter(|v| !v.is_empty());
    let locale = set("LC_ALL").or_else(|| set("LC_MESSAGES")).or_else(|| set("LANG")).unwrap_or_default();
    match locale.split(['.', '@']).next().unwrap_or("") {
        "" | "C" | "POSIX" => "en".into(),
        tag => tag.replace('_', "-"),
    }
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
    let reading = read(&mut collector);
    let mut names = names.join().expect("reading menu entries does not panic");
    names.learn(&reading.apps);
    let subjects = ai::subjects(&reading, |id| names.image(id), &Owner::of_this_machine());
    let known: &[Subject] = if setup.ai() { &subjects } else { &[] };
    let labels = setup.explainer().labels(&reading, &names, known);
    (reading, labels, subjects)
}

/// Prints the list once and exits, for scripts and for a quick look.
fn once(setup: &Setup) {
    let (Reading { apps, snapshot }, labels, _) = look_once(setup);
    let mut out = String::new();
    let (used, total) = (ui::size(snapshot.mem_used), ui::size(snapshot.mem_total));
    _ = writeln!(out, "CPU {:.1}%, memory {used} of {total}, {} processes\n", snapshot.cpu, snapshot.procs.len());
    _ = writeln!(out, "{:<28} {:>9} {:>6} {:>5}  WHAT IT IS", "APP", "MEMORY", "CPU", "PROCS");
    for app in &apps {
        let label = &labels[&app.id];
        let (name, what) = (ui::fit(&ui::clean(&label.name), 28), ui::clean(&label.what));
        _ = writeln!(out, "{name:<28} {:>9} {:>5.1}% {:>5}  {what}", ui::size(app.mem), app.cpu, app.pids.len());
    }
    print(&out);
}

fn show_prompt(setup: &Setup) {
    let (reading, labels, subjects) = look_once(setup);
    let mut out = String::from(if setup.ai() {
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
