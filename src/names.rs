//! Names and descriptions that are already on the machine, so the list reads well before (or without) any AI.

use crate::group::{App, Kind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::{env, fs};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub name: String,
    pub what: String,
    /// What the user loses by closing it. Only an AI answer has this.
    pub on_close: String,
}

pub struct LocalNames {
    /// By desktop file name, window class and command, all in lower case.
    desktop: HashMap<String, Label>,
    /// By app id. Services and containers are asked for once.
    asked: HashMap<String, Label>,
}

impl LocalNames {
    /// `language` is a tag such as `pt-BR`.
    pub fn load(language: &str) -> Self {
        let mut desktop = HashMap::new();
        for dir in desktop_dirs() {
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "desktop")
                    && let (Some(stem), Ok(text)) =
                        (path.file_stem().and_then(|s| s.to_str()), fs::read_to_string(&path))
                {
                    index_desktop(&mut desktop, stem, &text, language);
                }
            }
        }
        Self { desktop, asked: HashMap::new() }
    }

    /// Looks up services and containers not seen before. Runs `systemctl` and `docker`, so keep it off the screen thread.
    pub fn learn(&mut self, apps: &[App]) {
        let new = |kind: Kind, prefix: &str| -> Vec<String> {
            apps.iter()
                .filter(|a| a.kind == kind && !self.asked.contains_key(&a.id))
                .filter_map(|a| a.id.strip_prefix(prefix).map(String::from))
                .collect()
        };
        let (system, user) = (new(Kind::Service, "service:"), new(Kind::Service, "user-service:"));
        let containers = new(Kind::Container, "container:");
        for (prefix, units, user) in [("service:", system, false), ("user-service:", user, true)] {
            if units.is_empty() {
                continue;
            }
            let found = run(Command::new("timeout")
                .args(["5", "systemctl"])
                .args(user.then_some("--user"))
                .args(["show", "--property=Id,Description", "--"])
                .args(units.iter().map(|u| format!("{u}.service"))));
            let mut found = parse_units(&found);
            for unit in units {
                let label = unit_label(&unit, found.remove(&unit).unwrap_or_default());
                self.asked.insert(format!("{prefix}{unit}"), label);
            }
        }
        if !containers.is_empty() {
            let found = run(Command::new("timeout").args([
                "5",
                "docker",
                "ps",
                "--no-trunc",
                "--format",
                "{{.ID}}\t{{.Names}}\t{{.Image}}",
            ]));
            let mut found = parse_containers(&found);
            for id in containers {
                let label = found.remove(&id).unwrap_or(Label {
                    name: format!("container {id}"),
                    what: String::new(),
                    ..Default::default()
                });
                self.asked.insert(format!("container:{id}"), label);
            }
        }
    }

    /// The image a container runs, by app id.
    pub fn image(&self, id: &str) -> Option<String> {
        image_of(self.asked.get(id).filter(|_| id.starts_with("container:"))?)
    }

    pub fn label(&self, app: &App) -> Label {
        if let Some(label) = self.asked.get(&app.id) {
            return label.clone();
        }
        let id = app.id.split_once(':').map_or(app.id.as_str(), |(_, id)| id);
        let label = match app.kind {
            Kind::Kernel => {
                return Label {
                    name: "Linux kernel".into(),
                    what: "The core of the system. It cannot be closed.".into(),
                    ..Default::default()
                };
            }
            Kind::Desktop => self
                .desktop
                .get(&id.to_lowercase())
                .or_else(|| id.rsplit('.').next().and_then(|last| self.desktop.get(&last.to_lowercase()))),
            Kind::Program => self.desktop.get(&id.to_lowercase()),
            Kind::Service | Kind::Container => None,
        };
        label.cloned().unwrap_or_else(|| {
            let short = if app.kind == Kind::Desktop { id.rsplit('.').next().unwrap_or(id) } else { id };
            Label { name: short.to_string(), what: String::new(), ..Default::default() }
        })
    }
}

/// Output of a helper command, empty when it is missing or fails: names are a nicety, not a requirement.
/// Start it through `timeout`, because a stuck Docker daemon never answers.
fn run(command: &mut Command) -> String {
    let output = command.stdin(Stdio::null()).stderr(Stdio::null()).output();
    output.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

fn desktop_dirs() -> Vec<PathBuf> {
    let home = env::var("HOME").unwrap_or_default();
    let data_home = env::var("XDG_DATA_HOME").unwrap_or_else(|_| format!("{home}/.local/share"));
    let system = env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    // Later entries win, and a user's own file overrides the system's.
    let mut dirs: Vec<String> = system.split(':').rev().map(String::from).collect();
    dirs.push("/var/lib/flatpak/exports/share".into());
    dirs.push("/var/lib/snapd/desktop".into());
    dirs.push(data_home);
    dirs.into_iter().map(|d| PathBuf::from(d).join("applications")).collect()
}

fn index_desktop(index: &mut HashMap<String, Label>, stem: &str, text: &str, language: &str) {
    let mut fields: HashMap<&str, &str> = HashMap::new();
    let entry = text.lines().skip_while(|l| l.trim() != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('['));
    for (key, value) in entry.filter_map(|l| l.split_once('=')) {
        fields.insert(key.trim(), value.trim());
    }
    let full = language.replace('-', "_");
    let short = full.split('_').next().unwrap_or_default();
    let localized = |key: &str| {
        [format!("{key}[{full}]"), format!("{key}[{short}]"), key.to_string()]
            .iter()
            .find_map(|k| fields.get(k.as_str()).copied())
    };
    let Some(name) = localized("Name") else { return };
    let label =
        Label { name: name.into(), what: localized("Comment").unwrap_or_default().into(), ..Default::default() };

    let command = fields
        .get("Exec")
        .and_then(|exec| exec.split_whitespace().find(|w| *w != "env" && !w.contains('=')))
        .map(|path| path.trim_matches('"').rsplit('/').next().unwrap_or(path).to_lowercase())
        // Launchers shared by many programs would give all of them the same name.
        .filter(|c| {
            !["sh", "bash", "python3", "flatpak", "snap", "gapplication", "gnome-control-center"].contains(&c.as_str())
        });
    index.insert(stem.to_lowercase(), label.clone());
    // Hidden entries are link handlers and helpers, not the program itself.
    if fields.get("NoDisplay").is_some_and(|v| v.eq_ignore_ascii_case("true")) {
        return;
    }
    for key in fields.get("StartupWMClass").map(|c| c.to_lowercase()).into_iter().chain(command) {
        index.entry(key).or_insert_with(|| label.clone());
    }
}

fn unit_label(unit: &str, description: String) -> Label {
    // `org.gnome.Shell@x11` is an address, and its description is the name people know.
    if !description.is_empty() && ["org.", "com.", "snap.", "app-"].iter().any(|p| unit.starts_with(p)) {
        return Label { name: description, what: String::new(), ..Default::default() };
    }
    Label { name: unit.into(), what: description, ..Default::default() }
}

/// `systemctl show` prints one block of `Key=value` lines per unit, separated by blank lines.
fn parse_units(text: &str) -> HashMap<String, String> {
    text.split("\n\n")
        .filter_map(|block| {
            let field = |key: &str| block.lines().find_map(|l| l.strip_prefix(key));
            let unit = field("Id=")?.trim_end_matches(".service").to_string();
            // Without a description systemd repeats the unit name.
            let what = field("Description=").filter(|d| d.trim_end_matches(".service") != unit)?;
            Some((unit, what.to_string()))
        })
        .collect()
}

fn parse_containers(text: &str) -> HashMap<String, Label> {
    text.lines()
        .filter_map(|line| {
            let mut columns = line.split('\t');
            let (id, name, image) = (columns.next()?, columns.next()?, columns.next()?);
            Some((
                id.get(..12)?.to_string(),
                Label { name: name.into(), what: format!("{RUNNING}{image}"), ..Default::default() },
            ))
        })
        .collect()
}

const RUNNING: &str = "Container running ";

fn image_of(label: &Label) -> Option<String> {
    label.what.strip_prefix(RUNNING).map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, kind: Kind) -> App {
        App { id: id.into(), kind, pids: vec![], roots: vec![], cpu: 0.0, mem: 0, parts: vec![] }
    }
    fn names(files: &[(&str, &str)], language: &str) -> LocalNames {
        let mut desktop = HashMap::new();
        for (stem, text) in files {
            index_desktop(&mut desktop, stem, text, language);
        }
        LocalNames { desktop, asked: HashMap::new() }
    }
    const BROWSER: &str = "#!/usr/bin/env xdg-open\n[Desktop Entry]\nName=Web Browser\nComment=Access the Internet\nComment[pt_BR]=Acessar a internet\n\
        Exec=/usr/bin/web-browser-stable %U\n[Desktop Action new-window]\nName=New Window\n";

    #[test]
    fn desktop_file_gives_name_and_translated_comment() {
        let label = names(&[("org.example.Browser", BROWSER)], "pt-BR")
            .label(&app("desktop:org.example.Browser", Kind::Desktop));
        assert_eq!(
            label,
            Label { name: "Web Browser".into(), what: "Acessar a internet".into(), ..Default::default() }
        );
        let label =
            names(&[("org.example.Browser", BROWSER)], "de").label(&app("desktop:org.example.Browser", Kind::Desktop));
        assert_eq!(label.what, "Access the Internet");
    }

    #[test]
    fn an_app_without_a_matching_file_is_found_by_its_command_or_keeps_a_readable_name() {
        let names = names(
            &[("editor", "[Desktop Entry]\nName=Nice Editor\nExec=/usr/share/ed/vscodium --new-window %F\n")],
            "en",
        );
        assert_eq!(names.label(&app("desktop:com.example.VSCodium", Kind::Desktop)).name, "Nice Editor");
        assert_eq!(names.label(&app("program:vscodium", Kind::Program)).name, "Nice Editor");
        assert_eq!(names.label(&app("desktop:org.gnome.Unknown", Kind::Desktop)).name, "Unknown");
        assert_eq!(names.label(&app("program:cargo", Kind::Program)).name, "cargo");
    }

    #[test]
    fn a_shared_launcher_does_not_name_every_program_it_starts() {
        let names = names(&[("game", "[Desktop Entry]\nName=Some Game\nExec=python3 /opt/game.py\n")], "en");
        assert_eq!(names.label(&app("program:python3", Kind::Program)).name, "python3");
    }

    #[test]
    fn a_hidden_link_handler_does_not_name_the_program() {
        let names = names(
            &[("tool-url", "[Desktop Entry]\nName=Tool URL Handler\nExec=/usr/bin/tool --url %u\nNoDisplay=true\n")],
            "en",
        );
        assert_eq!(names.label(&app("program:tool", Kind::Program)).name, "tool");
        assert_eq!(names.label(&app("desktop:tool-url", Kind::Desktop)).name, "Tool URL Handler");
    }

    #[test]
    fn a_reverse_dns_unit_is_called_by_its_description() {
        assert_eq!(unit_label("org.gnome.Shell@x11", "GNOME Shell on X11".into()).name, "GNOME Shell on X11");
        assert_eq!(unit_label("org.example.Thing", String::new()).name, "org.example.Thing");
        let nginx = unit_label("nginx", "A web server".into());
        assert_eq!((nginx.name.as_str(), nginx.what.as_str()), ("nginx", "A web server"));
    }

    #[test]
    fn unit_and_container_output_is_read() {
        let units = parse_units(
            "Id=redis-server.service\nDescription=Advanced key-value store\n\nId=x.service\nDescription=x.service\n",
        );
        assert_eq!(units, HashMap::from([("redis-server".into(), "Advanced key-value store".into())]));
        let found = parse_containers("4d9a82ddc130ef977e86bd99\tshop-db-1\tpostgres:18-alpine\nbroken line\n");
        assert_eq!(image_of(&found["4d9a82ddc130"]), Some("postgres:18-alpine".into()));
        assert_eq!(
            found["4d9a82ddc130"],
            Label {
                name: "shop-db-1".into(),
                what: "Container running postgres:18-alpine".into(),
                ..Default::default()
            }
        );
    }
}
