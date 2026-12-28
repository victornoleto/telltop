//! Answers kept on disk, so that a program is explained once and not on every start.

use super::Subject;
use crate::names::Label;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Raise it when the explain prompt changes enough to make old answers look out of place.
const VERSION: u32 = 1;

pub struct Cache {
    file: PathBuf,
    language: String,
    entries: HashMap<String, Label>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    entries: HashMap<String, Label>,
}

impl Cache {
    pub fn open(file: PathBuf, language: &str) -> Self {
        let entries = read(&file);
        Self { file, language: language.into(), entries }
    }

    /// The whole identity is the key: another executable behind the same name is another program.
    fn key(&self, subject: &Subject) -> String {
        format!("{} {}", self.language, serde_json::to_string(subject).unwrap_or_default())
    }

    pub fn get(&self, subject: &Subject) -> Option<&Label> {
        self.entries.get(&self.key(subject))
    }

    pub fn insert(&mut self, subject: &Subject, label: Label) {
        self.entries.insert(self.key(subject), label);
    }

    pub fn save(&self) -> std::io::Result<()> {
        // Another telltop may have learned something since this one read the file.
        let mut entries = read(&self.file);
        entries.extend(self.entries.clone());
        if let Some(dir) = self.file.parent() {
            fs::create_dir_all(dir)?;
        }
        // Written aside and renamed, so that a crash never leaves half a file.
        let aside = self.file.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&aside, serde_json::to_vec(&Stored { version: VERSION, entries })?)?;
        fs::rename(&aside, &self.file)
    }
}

/// Anything unreadable counts as empty: the answers can be asked for again.
fn read(file: &Path) -> HashMap<String, Label> {
    let stored: Option<Stored> = fs::read(file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
    stored.filter(|s| s.version == VERSION).map(|s| s.entries).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subject(name: &str) -> Subject {
        Subject {
            key: format!("service:{name}"),
            kind: "service",
            name: name.into(),
            executable: String::new(),
            inside: String::new(),
        }
    }
    fn file(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("telltop-test-{}-{test}", std::process::id()));
        _ = fs::remove_dir_all(&dir);
        dir.join("deep/apps.json")
    }
    fn label(name: &str) -> Label {
        Label { name: name.into(), what: "w".into(), on_close: "c".into() }
    }

    #[test]
    fn answers_survive_a_restart_per_language() {
        let file = file("restart");
        let mut cache = Cache::open(file.clone(), "pt-BR");
        cache.insert(&subject("nginx"), label("Nginx"));
        cache.save().unwrap();
        assert_eq!(Cache::open(file.clone(), "pt-BR").get(&subject("nginx")), Some(&label("Nginx")));
        assert_eq!(Cache::open(file.clone(), "de").get(&subject("nginx")), None);
        // The same id with another executable is another program.
        let other = Subject { executable: "/opt/nginx".into(), ..subject("nginx") };
        assert_eq!(Cache::open(file, "pt-BR").get(&other), None);
    }

    #[test]
    fn two_running_copies_do_not_erase_each_other() {
        let file = file("two");
        let (mut a, mut b) = (Cache::open(file.clone(), "en"), Cache::open(file.clone(), "en"));
        a.insert(&subject("a"), label("A"));
        a.save().unwrap();
        b.insert(&subject("b"), label("B"));
        b.save().unwrap();
        let both = Cache::open(file, "en");
        assert!(both.get(&subject("a")).is_some() && both.get(&subject("b")).is_some());
    }

    #[test]
    fn a_broken_or_old_file_is_an_empty_cache() {
        let file = file("broken");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        for text in ["{not json", "", r#"{"version":0,"entries":{}}"#, "[]"] {
            fs::write(&file, text).unwrap();
            let mut cache = Cache::open(file.clone(), "en");
            assert_eq!(cache.get(&subject("a")), None);
            cache.insert(&subject("a"), label("A"));
            cache.save().unwrap();
            assert!(Cache::open(file.clone(), "en").get(&subject("a")).is_some(), "recovers from {text:?}");
        }
    }
}
