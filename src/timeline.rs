//! When each step of the start was done, counted from the moment Windows made the
//! process. One line in the log says where the time went.

use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static STEPS: Mutex<Vec<(&str, u64)>> = Mutex::new(Vec::new());
static BORN: OnceLock<(Instant, u64)> = OnceLock::new();

/// Milliseconds since the process was made.
fn age() -> u64 {
    let (first_asked, age_then) = BORN.get_or_init(|| (Instant::now(), crate::webview::process_age_ms()));
    age_then + first_asked.elapsed().as_millis() as u64
}

/// `step` is done. Only the first time counts.
pub fn mark(step: &'static str) {
    if let Ok(mut steps) = STEPS.lock() {
        if !steps.iter().any(|(name, _)| *name == step) {
            steps.push((step, age()));
        }
    }
}

/// The browser is on screen: write down how it got there. Later windows change nothing.
pub fn finish() {
    static DONE: OnceLock<()> = OnceLock::new();
    if DONE.set(()).is_ok() {
        mark("drawn");
        let steps = STEPS.lock().map(|s| describe(&s)).unwrap_or_default();
        crate::log_info!("start in ms: {steps}");
    }
}

fn describe(steps: &[(&str, u64)]) -> String {
    let parts: Vec<_> = steps.iter().map(|(name, at)| format!("{name} {at}")).collect();
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_count_once_and_in_order() {
        mark("a");
        mark("b");
        mark("a");
        let steps = STEPS.lock().unwrap().clone();
        assert_eq!(steps.iter().map(|s| s.0).collect::<Vec<_>>(), ["a", "b"]);
        assert!(steps[0].1 <= steps[1].1);
        assert_eq!(describe(&[("window", 40), ("drawn", 300)]), "window 40, drawn 300");
    }
}
