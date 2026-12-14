//! Fuzzes `lsty_tui::fuzzing::hints_property`.

#![no_main]

use std::panic::{catch_unwind, take_hook};

use libfuzzer_sys::fuzz_target;

fuzz_target!(
    // The check says the list after its panic's message, as the panic
    // unwinds: the hook that aborts before unwinding goes, and the run
    // aborts once the panic leaves the check.
    init: drop(take_hook()),
    |data: &[u8]| {
        if catch_unwind(|| lsty_tui::fuzzing::hints_property(data)).is_err() {
            std::process::abort();
        }
    }
);
