mod actions;
mod ai;
mod collect;
mod config;
mod group;
mod names;
mod ui;

use actions::Me;
use names::{Label, LocalNames};
use ratatui::crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind, MouseEventKind};
use ratatui::crossterm::execute;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{IsTerminal, Write as _, stdout};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};
use ui::{Action, Reading, Theme, Ui};

const REFRESH: Duration = Duration::from_secs(2);

enum Msg {
    Input(Event),
    Reading(Arc<Reading>),
    Labels(HashMap<String, Label>),
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("--once") => {
            once();
            return ExitCode::SUCCESS;
        }
        Some(other) => {
            eprintln!("telltop: unknown option {other}");
            return ExitCode::FAILURE;
        }
    }
    if !stdout().is_terminal() {
        eprintln!("telltop needs a terminal. For plain text use: telltop --once");
        return ExitCode::FAILURE;
    }
    let mut terminal = ratatui::init();
    // ratatui restores the screen on a panic, and the mouse has to go back too.
    let restore = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        _ = execute!(stdout(), DisableMouseCapture);
        restore(info);
    }));
    _ = execute!(stdout(), EnableMouseCapture);
    let result = run(&mut terminal);
    _ = execute!(stdout(), DisableMouseCapture);
    ratatui::restore();
    if let Err(error) = result {
        eprintln!("telltop: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run(terminal: &mut ratatui::DefaultTerminal) -> std::io::Result<()> {
    let (tx, rx) = channel();
    let (to_names, names_rx) = channel();
    let (input, readings) = (tx.clone(), tx.clone());
    thread::spawn(move || read_input(&input));
    let (look_now, looks) = channel();
    thread::spawn(move || read_machine(&readings, &looks));
    thread::spawn(move || find_names(&names_rx, &tx));

    let theme = Theme::detect();
    let mut ui = Ui::new(Me { pid: std::process::id() as i32, uid: rustix::process::getuid().as_raw() });
    loop {
        terminal.draw(|frame| ui::draw(frame, &mut ui, &theme))?;
        // Take everything that is waiting, so that a burst of input costs one frame.
        let Ok(first) = rx.recv() else { return Ok(()) };
        for msg in std::iter::once(first).chain(rx.try_iter()) {
            let now = Instant::now();
            match msg {
                Msg::Input(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                    match ui.key(key, now) {
                        Action::None => {}
                        Action::Quit => return Ok(()),
                        Action::Signal { targets, force } => {
                            ui.signalled(actions::signal(&targets, force), now);
                            _ = look_now.send(());
                        }
                    }
                }
                Msg::Input(Event::Mouse(mouse)) => ui.mouse(mouse, now),
                Msg::Input(_) => {}
                Msg::Reading(reading) => {
                    if reading.apps.iter().any(|app| !ui.labels.contains_key(&app.id)) {
                        _ = to_names.send(reading.clone());
                    }
                    ui.update(reading, now);
                }
                Msg::Labels(labels) => ui.labels.extend(labels),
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

/// Reads every `REFRESH`, or shortly after a message on `looks`, so that a closed program leaves the list at once.
fn read_machine(tx: &Sender<Msg>, looks: &Receiver<()>) {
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
        wait = REFRESH;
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

fn find_names(rx: &Receiver<Arc<Reading>>, tx: &Sender<Msg>) {
    let mut names = LocalNames::load(&system_language());
    while let Ok(reading) = rx.recv() {
        names.learn(&reading.apps);
        let labels = reading.apps.iter().map(|app| (app.id.clone(), names.label(app))).collect();
        if tx.send(Msg::Labels(labels)).is_err() {
            return;
        }
    }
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

/// Prints the list once and exits, for scripts and for a quick look.
fn once() {
    let mut collector = collect::Collector::new();
    collector.sample();
    thread::sleep(Duration::from_secs(1));
    let Reading { apps, snapshot } = read(&mut collector);
    let mut names = LocalNames::load(&system_language());
    names.learn(&apps);
    let mut out = String::new();
    let (used, total) = (ui::size(snapshot.mem_used), ui::size(snapshot.mem_total));
    _ = writeln!(out, "CPU {:.1}%, memory {used} of {total}, {} processes\n", snapshot.cpu, snapshot.procs.len());
    _ = writeln!(out, "{:<28} {:>9} {:>6} {:>5}  WHAT IT IS", "APP", "MEMORY", "CPU", "PROCS");
    for app in &apps {
        let label = names.label(app);
        let (name, what) = (ui::fit(&ui::clean(&label.name), 28), ui::clean(&label.what));
        _ = writeln!(out, "{name:<28} {:>9} {:>5.1}% {:>5}  {what}", ui::size(app.mem), app.cpu, app.pids.len());
    }
    // `telltop --once | head` closes the pipe early, which is not an error.
    _ = stdout().write_all(out.as_bytes());
}
