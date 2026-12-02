//! The channel of the messages about a spec — warnings, advice, notes —, each one indented line of the error output:
//! held while `draw` draws a spec and printed under its result line, or printed at once.

use std::sync::Mutex;

/// The messages held for the spec being drawn; None — nothing is held and each is printed at once.
pub(crate) static HELD: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// A message of the spec: `warning: …`, `advice: …`, `note: …`.
pub fn say(text: String) {
    let mut held = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match held.as_mut() {
        Some(messages) => messages.push(text),
        None => eprintln!("  {text}"),
    }
}

/// From now on the messages are held until `release`.
pub fn hold() {
    *HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Vec::new());
}

/// Prints the messages held, in the order they came, and prints the next ones at once.
pub fn release() {
    let held = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    for text in held.into_iter().flatten() {
        eprintln!("  {text}");
    }
}

/// Runs `work` with its messages dropped: they belong to a picture that is never drawn — the geometry `check`
/// builds on its way. What was held before stays held.
pub fn muted<T>(work: impl FnOnce() -> T) -> T {
    let before = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).replace(Vec::new());
    let result = work();
    *HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = before;
    result
}
