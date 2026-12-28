//! Names and descriptions that are already on the machine or in the catalogue, so the list reads well before (or without)
//! any AI.

use crate::ai::merge;
use crate::catalog;
use crate::group::{App, Kind};
use crate::text::{Text, fill};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::{env, fs};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub name: String,
    pub what: String,
    /// What the user loses by closing it. Only the catalogue and the AI know this.
    pub on_close: String,
}

pub struct LocalNames {
    /// By desktop file name, window class and command, all in lower case.
    desktop: HashMap<String, Label>,
    /// By app id. Services and containers are asked for once.
    asked: HashMap<String, Label>,
    /// The image each container runs, by app id.
    images: HashMap<String, String>,
    /// The ports of this machine that lead to each container, by app id, as they were when it was first seen. One that
    /// restarts on another random port keeps the old one here: to follow it, ask again with the ports.
    pub ports: HashMap<String, Vec<u16>>,
    text: &'static Text,
    /// False when the texts are in English because telltop does not speak the language of the user.
    speaks: bool,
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
        Self::with(desktop, language)
    }

    pub fn with(desktop: HashMap<String, Label>, language: &str) -> Self {
        Self {
            desktop,
            asked: HashMap::new(),
            images: HashMap::new(),
            ports: HashMap::new(),
            text: Text::of(language),
            speaks: Text::speaking(language).is_some(),
        }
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
                "{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.Ports}}",
            ]));
            let mut found = parse_containers(&found);
            for id in containers {
                let mut label = Label { name: format!("container {id}"), ..Default::default() };
                if let Some(Container { name, image, ports }) = found.remove(&id) {
                    label = Label { name, what: fill(self.text.container_running, &[&image]), ..Default::default() };
                    self.images.insert(format!("container:{id}"), image);
                    self.ports.insert(format!("container:{id}"), ports);
                }
                self.asked.insert(format!("container:{id}"), label);
            }
        }
    }

    /// The image a container runs, by app id.
    pub fn image(&self, id: &str) -> Option<String> {
        self.images.get(id).cloned()
    }

    /// True when there is nothing left to ask the AI about the program itself.
    pub fn explains(&self, app: &App) -> bool {
        self.speaks && self.known(app).is_some()
    }

    fn known(&self, app: &App) -> Option<Label> {
        match app.kind {
            // The name of a container is the owner's own. The image says what runs in it.
            Kind::Container => catalog::find(&format!("image:{}", without_tag(self.images.get(&app.id)?)), self.text),
            _ => catalog::find(&app.id, self.text),
        }
    }

    pub fn label(&self, app: &App) -> Label {
        let id = app.id.split_once(':').map_or(app.id.as_str(), |(_, id)| id);
        let menu = match app.kind {
            Kind::Kernel => {
                return Label {
                    name: self.text.kernel.into(),
                    what: self.text.kernel_what.into(),
                    on_close: self.text.kernel_on_close.into(),
                };
            }
            Kind::Desktop => self
                .desktop
                .get(&id.to_lowercase())
                .or_else(|| id.rsplit('.').next().and_then(|last| self.desktop.get(&last.to_lowercase()))),
            Kind::Program => self.desktop.get(&id.to_lowercase()),
            Kind::Service | Kind::Container => None,
        };
        let local = self.asked.get(&app.id).or(menu).cloned().unwrap_or_else(|| {
            let short = if app.kind == Kind::Desktop { id.rsplit('.').next().unwrap_or(id) } else { id };
            Label { name: short.to_string(), what: String::new(), ..Default::default() }
        });
        let Some(known) = self.known(app) else { return local };
        // Without a menu entry, the local name is only an identifier.
        merge(if menu.is_none() && app.kind == Kind::Desktop { Kind::Program } else { app.kind }, &local, &known)
    }
}

/// Output of a helper command, empty when it is missing or fails: names and ports are a nicety, not a requirement.
/// Start it through `timeout`, because a stuck Docker daemon never answers.
pub fn run(command: &mut Command) -> String {
    let output = command.stdin(Stdio::null()).stderr(Stdio::null()).output();
    output.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// The same for one that is asked again and again: `None` says that it is not worth another try.
pub fn answer(command: &mut Command) -> Option<String> {
    let output = command.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// `localhost:5000/acme/shop:1.2` gives `localhost:5000/acme/shop`.
fn without_tag(image: &str) -> &str {
    let name = image.rfind('/').map_or(0, |at| at + 1);
    &image[..image[name..].find([':', '@']).map_or(image.len(), |at| name + at)]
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

/// What `docker ps` says about a container.
#[derive(Debug, Default, PartialEq)]
struct Container {
    name: String,
    image: String,
    /// Ports of this machine that lead to it.
    ports: Vec<u16>,
}

/// `127.0.0.1:3000-3002->80-82/tcp, 8000/tcp` gives 3000, 3001 and 3002. The other one is only open inside.
fn published(ports: &str) -> Vec<u16> {
    let range = |one: &str| {
        let (outside, inside) = one.split_once("->")?;
        let range = outside.rsplit(':').next().filter(|_| inside.ends_with("/tcp"))?;
        let (first, last) = range.split_once('-').unwrap_or((range, range));
        Some(first.parse::<u16>().ok()?..=last.parse().ok()?)
    };
    ports.split(", ").filter_map(range).flatten().collect()
}

/// By short id.
fn parse_containers(text: &str) -> HashMap<String, Container> {
    text.lines()
        .filter_map(|line| {
            let mut columns = line.split('\t');
            let (id, name, image) = (columns.next()?, columns.next()?, columns.next()?);
            let ports = published(columns.next().unwrap_or_default());
            Some((id.get(..12)?.to_string(), Container { name: name.into(), image: image.into(), ports }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, kind: Kind) -> App {
        App { id: id.into(), kind, ..Default::default() }
    }
    fn names(files: &[(&str, &str)], language: &str) -> LocalNames {
        let mut desktop = HashMap::new();
        for (stem, text) in files {
            index_desktop(&mut desktop, stem, text, language);
        }
        LocalNames::with(desktop, language)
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
            &[("editor", "[Desktop Entry]\nName=Nice Editor\nExec=/usr/share/ed/nicedit --new-window %F\n")],
            "en",
        );
        assert_eq!(names.label(&app("desktop:com.example.NicEdit", Kind::Desktop)).name, "Nice Editor");
        assert_eq!(names.label(&app("program:nicedit", Kind::Program)).name, "Nice Editor");
        assert_eq!(names.label(&app("desktop:org.gnome.Unknown", Kind::Desktop)).name, "Unknown");
        assert_eq!(names.label(&app("program:mytool", Kind::Program)).name, "mytool");
    }

    #[test]
    fn a_shared_launcher_does_not_name_every_program_it_starts() {
        let names = names(&[("game", "[Desktop Entry]\nName=Some Game\nExec=python3 /opt/game.py\n")], "en");
        assert_ne!(names.label(&app("program:python3", Kind::Program)).name, "Some Game");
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
    fn common_programs_are_explained_without_any_ai() {
        let mut names = names(&[("org.mozilla.firefox", "[Desktop Entry]\nName=Web Fox\nComment=Browse\n")], "pt-BR");
        for (id, name, what) in
            [("service:mysql@8-main", "mysql@8-main", "MySQL Server"), ("service:mine", "mine", "My own")]
        {
            names.asked.insert(id.into(), Label { name: name.into(), what: what.into(), ..Default::default() });
        }
        for (id, name, image) in
            [("container:a", "shop-db-1", "postgres:18-alpine"), ("container:b", "shop-1", "acme/shop:latest")]
        {
            names.images.insert(id.into(), image.into());
            names.asked.insert(id.into(), Label { name: name.into(), what: image.into(), ..Default::default() });
        }
        let label = |id: &str, kind: Kind| names.label(&app(id, kind));
        let database = "Banco de dados de outros programas";
        for (id, kind, name, what) in [
            ("desktop:org.mozilla.firefox", Kind::Desktop, "Web Fox", "Navegador de internet"),
            ("desktop:x-terminal-emulator", Kind::Desktop, "Terminal", "Janela para digitar comandos"),
            ("service:mysql@8-main", Kind::Service, "MySQL 8-main", database),
            ("container:a", Kind::Container, "shop-db-1", database),
            ("container:b", Kind::Container, "shop-1", "acme/shop:latest"),
            ("service:mine", Kind::Service, "mine", "My own"),
            ("kernel", Kind::Kernel, "Kernel do Linux", "O núcleo do sistema"),
        ] {
            let label = label(id, kind);
            assert_eq!((label.name.as_str(), label.what.as_str()), (name, what), "{id}");
        }
        assert!(label("container:a", Kind::Container).on_close.starts_with("Os programas"));
        assert_eq!(label("kernel", Kind::Kernel).on_close, "Não pode ser fechado.");
        assert_eq!(label("user-service:gvfs-daemon", Kind::Service).name, "gvfs-daemon", "no better name");
    }

    #[test]
    fn another_language_still_gets_its_explanations_from_the_ai() {
        let explains = |language: &str, id: &str| names(&[], language).explains(&app(id, Kind::Program));
        for language in ["en", "pt-BR", "pt", "es-MX"] {
            assert!(explains(language, "program:claude"), "{language}");
            assert!(!explains(language, "program:mine"), "{language}");
        }
        assert!(!explains("fr", "program:claude"));
        let label = names(&[], "fr").label(&app("program:claude", Kind::Program));
        assert_eq!(label.what, "Coding assistant", "until the answer comes");
    }

    #[test]
    fn the_name_of_an_image_ends_before_its_tag() {
        for image in ["postgres", "postgres:18-alpine", "postgres@sha256:ab12", "postgres:18@sha256:ab12"] {
            assert_eq!(without_tag(image), "postgres");
        }
        assert_eq!(without_tag("localhost:5000/acme/shop:1.2"), "localhost:5000/acme/shop");
    }

    #[test]
    fn unit_and_container_output_is_read() {
        let units = parse_units(
            "Id=redis-server.service\nDescription=Advanced key-value store\n\nId=x.service\nDescription=x.service\n",
        );
        assert_eq!(units, HashMap::from([("redis-server".into(), "Advanced key-value store".into())]));
        let found = parse_containers(
            "4d9a82ddc130ef977e86bd99\tshop-db-1\tpostgres:18-alpine\t127.0.0.1:55432->5432/tcp\nbroken line\n",
        );
        let shop = Container { name: "shop-db-1".into(), image: "postgres:18-alpine".into(), ports: vec![55432] };
        assert_eq!(found, HashMap::from([("4d9a82ddc130".into(), shop)]));
    }

    #[test]
    fn only_the_ports_of_this_machine_count() {
        for (ports, want) in [
            ("127.0.0.1:55432->5432/tcp", &[55432][..]),
            ("0.0.0.0:80->80/tcp, [::]:80->80/tcp, 0.0.0.0:443->443/tcp", &[80, 80, 443]),
            ("0.0.0.0:3000-3002->3000-3002/tcp", &[3000, 3001, 3002]),
            ("8000/tcp, 9000/tcp, 127.0.0.1:9443->9443/tcp", &[9443]),
            ("0.0.0.0:53->53/udp, 0.0.0.0:99999->1/tcp, nonsense", &[]),
            ("", &[]),
        ] {
            assert_eq!(published(ports), want, "{ports:?}");
        }
    }
}
