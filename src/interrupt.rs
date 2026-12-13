//! The flag Ctrl-C raises to stop a task and not rig (D41). Plain `std`: the signal handler
//! that raises it is the platform's, and whoever waits checks it.

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Default)]
pub struct Interrupt(AtomicBool);

impl Interrupt {
    pub const fn new() -> Interrupt {
        Interrupt(AtomicBool::new(false))
    }

    /// Only touches an atomic, so a signal handler may call it.
    pub fn raise(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_raised(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    pub fn clear(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
