//! What `--check` keeps to explain itself when the page does not report.
//!
//! The page walks through itself and reports at the end. When no report
//! comes, the one thing known on this side is what the page asked for and
//! when: the last request shows how far the walk got, and a long gap shows
//! where it waited.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Most requests kept; older ones are dropped.
const MAX_KEPT: usize = 400;

/// The requests the page made, each with the time since the app started.
pub struct Trace {
    started: Instant,
    calls: Mutex<Vec<(Duration, String)>>,
}

impl Default for Trace {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            calls: Mutex::default(),
        }
    }
}

impl Trace {
    /// Notes a request made now.
    pub fn note(&self, command: &str) {
        self.note_at(self.started.elapsed(), command);
    }

    fn note_at(&self, at: Duration, command: &str) {
        let mut calls = self
            .calls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if calls.len() == MAX_KEPT {
            calls.remove(0);
        }
        // Command names are the app's own; one from outside is cut short.
        calls.push((
            at,
            command
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .take(40)
                .collect(),
        ));
    }

    /// The requests in order, a run of the same one written once:
    /// `start 0.1, routine 0.3, roles x9 1.2 to 13.4`.
    pub fn summary(&self) -> String {
        let calls = self
            .calls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let seconds = |at: &Duration| format!("{:.1}", at.as_secs_f64());
        let mut parts: Vec<String> = Vec::new();
        let mut index = 0;
        while let Some((first, name)) = calls.get(index) {
            let run = calls[index..]
                .iter()
                .take_while(|(_, other)| other == name)
                .count();
            parts.push(match calls.get(index + run - 1) {
                Some((last, _)) if run > 1 => {
                    format!("{name} x{run} {} to {}", seconds(first), seconds(last))
                }
                _ => format!("{name} {}", seconds(first)),
            });
            index += run;
        }
        if parts.is_empty() {
            "the page asked for nothing".to_string()
        } else {
            parts.join(", ")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_shows_how_far_the_page_got_and_where_it_waited() {
        let trace = Trace::default();
        assert_eq!(trace.summary(), "the page asked for nothing");
        let at = |tenths: u64| Duration::from_millis(tenths * 100);
        trace.note_at(at(1), "start");
        trace.note_at(at(3), "routine");
        for tenths in [12, 27, 42] {
            trace.note_at(at(tenths), "roles");
        }
        trace.note_at(at(330), "search");
        assert_eq!(
            trace.summary(),
            "start 0.1, routine 0.3, roles x3 1.2 to 4.2, search 33.0"
        );
    }

    #[test]
    fn the_trace_is_bounded_and_keeps_names_plain() {
        let trace = Trace::default();
        trace.note("plugin:dialog|open\u{1b}[2J");
        assert_eq!(
            trace.summary().split(' ').next(),
            Some("plugindialogopen2J")
        );
        for _ in 0..MAX_KEPT * 2 {
            trace.note("rungs");
        }
        assert!(
            trace.summary().starts_with(&format!("rungs x{MAX_KEPT} ")),
            "{}",
            trace.summary()
        );
    }
}
