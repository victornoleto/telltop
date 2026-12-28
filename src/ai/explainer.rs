//! Decides what to ask and when, so that a monitor left open all day costs next to nothing.

use super::{Cache, Subject, merge};
use crate::names::{Label, LocalNames};
use crate::text::{Text, fill};
use crate::ui::Reading;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Commands that come and go in a moment are not worth a question.
const SETTLE: Duration = Duration::from_secs(10);
/// How long to leave the provider alone after a failure.
const RETRY: Duration = Duration::from_secs(300);

/// Programs per request, and requests at a time. A model needs about a second per program, so small batches side by
/// side fill the screen in half the time of a big one.
pub const BATCH: usize = 8;
const PARALLEL: usize = 3;

pub struct Explainer {
    cache: Cache,
    /// True after the first look.
    looked: bool,
    /// When each subject showed up.
    seen: HashMap<String, Instant>,
    asked: HashSet<String>,
    waiting: usize,
    quiet_until: Option<Instant>,
    last_error: Option<String>,
    /// Answers by subject key. A program keeps its explanation when it gets too light to ask about.
    known: HashMap<String, Label>,
}

impl Explainer {
    pub fn new(cache: Cache) -> Self {
        Self {
            cache,
            looked: false,
            seen: HashMap::new(),
            asked: HashSet::new(),
            waiting: 0,
            quiet_until: None,
            last_error: None,
            known: HashMap::new(),
        }
    }

    /// The next batch, or nothing. Call it until it is empty, and hand each result to `answered`.
    pub fn next(&mut self, subjects: &[Subject], now: Instant) -> Vec<Subject> {
        // What was already running at start-up has settled.
        let since = if self.looked { now } else { now.checked_sub(SETTLE).unwrap_or(now) };
        self.looked = true;
        let before = std::mem::take(&mut self.seen);
        self.seen = subjects.iter().map(|s| (s.key.clone(), before.get(&s.key).copied().unwrap_or(since))).collect();
        if self.waiting >= PARALLEL || self.quiet_until.is_some_and(|until| now < until) {
            return Vec::new();
        }
        let wanted = |s: &&Subject| {
            now - self.seen[&s.key] >= SETTLE && !self.asked.contains(&s.key) && self.cache.get(s).is_none()
        };
        let batch: Vec<Subject> = subjects.iter().filter(wanted).take(BATCH).cloned().collect();
        self.asked.extend(batch.iter().map(|s| s.key.clone()));
        self.waiting += usize::from(!batch.is_empty());
        batch
    }

    /// Returns an error worth showing: the first of its kind, not each repetition.
    pub fn answered(
        &mut self,
        batch: &[Subject],
        answer: Result<HashMap<String, Label>, String>,
        now: Instant,
        text: &Text,
    ) -> Option<String> {
        self.waiting = self.waiting.saturating_sub(1);
        match answer {
            Ok(labels) => {
                for subject in batch {
                    if let Some(label) = labels.get(&subject.key) {
                        self.cache.insert(subject, label.clone());
                    }
                }
                self.last_error = None;
                self.cache.save().err().map(|e| fill(text.cache_failed, &[&e.to_string()]))
            }
            Err(error) => {
                self.quiet_until = Some(now + RETRY);
                for subject in batch {
                    self.asked.remove(&subject.key);
                }
                let news = self.last_error.as_ref() != Some(&error);
                self.last_error = Some(error.clone());
                news.then_some(error)
            }
        }
    }

    /// Local labels with everything known from the AI on top. Parts appear only when they were explained.
    pub fn labels(&mut self, reading: &Reading, names: &LocalNames, subjects: &[Subject]) -> HashMap<String, Label> {
        for subject in subjects {
            if let Some(label) = self.cache.get(subject) {
                self.known.insert(subject.key.clone(), label.clone());
            }
        }
        let mut labels = HashMap::new();
        for app in &reading.apps {
            let local = names.label(app);
            let label = self.known.get(&app.id).map_or(local.clone(), |ai| merge(app.kind, &local, ai));
            labels.insert(app.id.clone(), label);
            for part in &app.parts {
                let key = format!("{}/{}", app.id, part.key);
                if let Some(label) = self.known.get(&key).filter(|l| !l.what.is_empty() && !l.name.is_empty()) {
                    labels.insert(key, label.clone());
                }
            }
        }
        labels
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::subjects;
    use crate::ai::tests::{image, owner, reading};

    fn explainer(test: &str) -> Explainer {
        let dir = std::env::temp_dir().join(format!("telltop-explainer-{}-{test}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        Explainer::new(Cache::open(dir.join("apps.json"), "en"))
    }
    fn named(name: &str) -> Subject {
        Subject {
            key: format!("program:{name}"),
            kind: "program",
            name: name.into(),
            executable: String::new(),
            inside: String::new(),
        }
    }
    fn answers(batch: &[Subject]) -> HashMap<String, Label> {
        let label =
            |s: &Subject| Label { name: s.name.to_uppercase(), what: "Does things.".into(), on_close: "Stops.".into() };
        batch.iter().map(|s| (s.key.clone(), label(s))).collect()
    }
    const STEP: Duration = Duration::from_secs(2);

    #[test]
    fn asks_in_small_batches_side_by_side_and_never_twice() {
        let mut e = explainer("batches");
        let all: Vec<Subject> = (0..BATCH * PARALLEL + 3).map(|i| named(&format!("p{i}"))).collect();
        let now = Instant::now();
        let batches: Vec<Vec<Subject>> = (0..PARALLEL).map(|_| e.next(&all, now)).collect();
        assert_eq!(batches.concat(), all[..BATCH * PARALLEL], "heaviest first, without gaps");
        assert!(e.next(&all, now + STEP).is_empty(), "no more than {PARALLEL} at a time");
        let mut answer = answers(&batches[0]);
        answer.remove("program:p3");
        assert_eq!(e.answered(&batches[0], Ok(answer), now, Text::of("en")), None);
        assert_eq!(e.next(&all, now + STEP).len(), 3, "p3 was asked for already, even without an answer");
        for batch in &batches[1..] {
            e.answered(batch, Ok(answers(batch)), now, Text::of("en"));
        }
        assert!(e.next(&all, now + STEP).is_empty());
    }

    #[test]
    fn a_program_that_just_started_has_to_stay_a_while() {
        let mut e = explainer("settle");
        let now = Instant::now();
        let first = e.next(&[named("a")], now);
        e.answered(&first, Ok(answers(&first)), now, Text::of("en"));
        let both = [named("a"), named("b")];
        assert!(e.next(&both, now + STEP).is_empty());
        assert!(e.next(&[named("a")], now + STEP * 5).is_empty(), "b ended");
        assert!(e.next(&both, now + STEP * 6).is_empty(), "b is new again");
        assert_eq!(e.next(&both, now + STEP * 6 + SETTLE), [named("b")]);
    }

    #[test]
    fn it_has_to_stay_a_while_also_where_nothing_else_needs_a_question() {
        let mut e = explainer("quiet");
        let now = Instant::now();
        assert!(e.next(&[], now).is_empty(), "everything is explained already");
        assert!(e.next(&[named("a")], now + STEP).is_empty(), "a has just started");
        assert_eq!(e.next(&[named("a")], now + STEP + SETTLE), [named("a")]);
    }

    #[test]
    fn a_failure_is_told_once_and_tried_again_later() {
        let mut e = explainer("failure");
        let now = Instant::now();
        let first = e.next(&[named("a")], now);
        assert_eq!(e.answered(&first, Err("limit reached".into()), now, Text::of("en")), Some("limit reached".into()));
        assert!(e.next(&[named("a")], now + STEP).is_empty());
        let again = e.next(&[named("a")], now + RETRY);
        assert_eq!(again, [named("a")]);
        assert_eq!(
            e.answered(&again, Err("limit reached".into()), now + RETRY, Text::of("en")),
            None,
            "the same news again is noise"
        );
    }

    #[test]
    fn answers_replace_local_labels_and_stay_when_the_program_gets_lighter() {
        let (mut e, mut reading) = (explainer("labels"), reading());
        let names = LocalNames::load("en");
        let all = subjects(&reading, image, |_| false, &owner());
        let part = "desktop:com.example.Editor/extension:pub.big-thing";
        assert!(!e.labels(&reading, &names, &all).contains_key(part));
        let batch = e.next(&all, Instant::now());
        e.answered(&batch, Ok(answers(&batch)), Instant::now(), Text::of("en"));
        let labels = e.labels(&reading, &names, &all);
        assert_eq!((labels["service:mysql"].name.as_str(), labels[part].name.as_str()), ("MYSQL", "PUB.BIG-THING"));
        assert_eq!(labels["program:tiny"].name, "tiny", "not asked, so still local");

        reading.apps.iter_mut().for_each(|a| a.mem = 0);
        let labels = e.labels(&reading, &names, &[]);
        assert_eq!(labels["service:mysql"].name, "MYSQL");
    }
}
