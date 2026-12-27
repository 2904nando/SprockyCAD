//! Errors nobody expected: a panic somewhere in the program or in the kernel.
//!
//! They are caught where the work was started ([`guard`]), turned into an
//! ordinary error for whoever asked, and kept ([`reported`]) so the app can
//! show what happened and offer to report it. The program goes on.

use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// What went wrong, in enough detail to report.
#[derive(Clone, Debug, PartialEq)]
pub struct Crash {
    /// What the program said as it failed.
    pub message: String,
    /// Where in the source it failed.
    pub place: String,
    /// The calls that led there, innermost first, as far as they can be named.
    pub trace: String,
}

thread_local! {
    /// The panic that has just happened on this thread, noted by the hook, for `guard` to pick up.
    static FRESH: RefCell<Option<Crash>> = const { RefCell::new(None) };
    /// Crashes caught on this thread and not yet shown.
    static CAUGHT: RefCell<Vec<Crash>> = const { RefCell::new(Vec::new()) };
    static TRIPPED: Cell<bool> = const { Cell::new(false) };
}

/// Note every panic's details as it happens. Call once, when the program starts.
pub fn install() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_else(|| "no message".into());
        let place = info.location().map(|l| format!("{}:{}", tidy(l.file()), l.line())).unwrap_or_default();
        let trace = named_frames(&std::backtrace::Backtrace::force_capture().to_string());
        let _ = FRESH.try_with(|fresh| *fresh.borrow_mut() = Some(Crash { message, place, trace }));
        before(info);
    }));
}

/// Paths without the folders that say whose computer the program was built or run on.
pub fn tidy(text: &str) -> String {
    let mut text = text.replace('\\', "/");
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(|h| h.to_string_lossy().replace('\\', "/")).filter(|h| h.len() > 1) {
        text = text.replace(&home, "~");
    }
    // A dependency's source: keep the crate and the file.
    match text.find("/registry/src/") {
        Some(at) => text[at + 14..].split_once('/').map(|(_, rest)| rest.to_string()).unwrap_or(text),
        None => text,
    }
}

/// The lines of a backtrace that name functions, without the machinery of panicking itself.
fn named_frames(trace: &str) -> String {
    let frames: Vec<&str> = trace
        .lines()
        .filter_map(|line| line.trim().split_once(": ").filter(|(n, _)| n.parse::<u32>().is_ok()).map(|(_, name)| name))
        .filter(|name| !["std::", "core::", "alloc::", "rust_begin_unwind", "__rust", "backtrace", "sprocky_core::crash", "<unknown>"].iter().any(|skip| name.contains(skip)))
        .take(14)
        .collect();
    frames.join("\n")
}

/// Run `work`. If it panics, the panic stops here: it is returned as a [`Crash`] and kept for [`reported`].
pub fn guard<T>(work: impl FnOnce() -> T) -> Result<T, Crash> {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(done) => Ok(done),
        Err(payload) => {
            let crash = FRESH.with(|fresh| fresh.borrow_mut().take()).unwrap_or_else(|| Crash {
                message: payload.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_else(|| "no message".into()),
                place: String::new(),
                trace: String::new(),
            });
            CAUGHT.with(|caught| caught.borrow_mut().push(crash.clone()));
            Err(crash)
        }
    }
}

/// The crashes caught on this thread since this was last asked, oldest first.
pub fn reported() -> Vec<Crash> {
    CAUGHT.with(|caught| std::mem::take(&mut *caught.borrow_mut()))
}

/// For trying the safety net itself: the next command given to an engine on this thread fails as a bug in it would.
#[doc(hidden)]
pub fn trip() {
    TRIPPED.with(|t| t.set(true));
}

pub(crate) fn tripwire() {
    if TRIPPED.with(|t| t.replace(false)) {
        panic!("a deliberate failure, to try the safety net");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_is_caught_described_and_kept() {
        install();
        assert_eq!(guard(|| 2 + 2), Ok(4));
        assert!(reported().is_empty());
        let numbers: Vec<u32> = vec![];
        let crash = guard(|| numbers[std::hint::black_box(3)]).unwrap_err();
        assert!(crash.message.contains("index out of bounds"), "{crash:?}");
        assert!(crash.place.contains("crash.rs:"), "{crash:?}");
        assert_eq!(reported(), vec![crash]);
        assert!(reported().is_empty(), "each is handed over once");
    }

    #[test]
    fn paths_do_not_say_whose_computer_it_was() {
        assert_eq!(tidy("/Users/runner/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/cadrum-0.9.3/src/common/mesh.rs"), "cadrum-0.9.3/src/common/mesh.rs");
        std::env::set_var("HOME", "/home/ada");
        assert_eq!(tidy("/home/ada/Documents/SprockyCAD/Gearbox/housing.sprocky.json"), "~/Documents/SprockyCAD/Gearbox/housing.sprocky.json");
    }
}
