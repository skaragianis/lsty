//! The terminal interface of lsty.
//!
//! The screen is a model: it takes one message at a time (a key, a
//! reading, a tick) and returns the commands that [`run()`] carries out,
//! and it draws itself into a buffer. Nothing here reads the process. The
//! terminal comes in through [`CrosstermScreen`], the files to read and the
//! warnings through [`Start`], the clock and everything else through
//! [`Deps`], so the golden-frame driver of the `harness` feature can run
//! the model without a terminal.
#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests build paths of their own, which are UTF-8"
    )
)]

mod actions;
mod again;
mod candidates;
mod chips;
mod claimed;
mod cmdline;
mod cmdpool;
mod columns;
mod complete;
mod connective;
mod counts;
mod deps;
mod detail;
mod draw;
mod editview;
mod exact;
mod field;
mod filter;
mod filters;
mod focus;
mod grants;
mod help;
mod hint;
mod hints;
mod history;
mod hit;
mod insert;
mod jumps;
mod layout;
mod line;
mod live;
mod messages;
mod model;
mod motion;
mod mouse;
mod moves;
mod msg;
mod open;
mod output;
mod panel;
mod peek;
mod picker;
mod popup;
mod press;
mod prompt;
mod reldate;
mod retell;
mod rows;
mod run;
mod said;
mod search;
mod segments;
mod session;
mod set;
mod setform;
mod setshow;
mod sidebar;
mod signals;
mod sizes;
mod sorting;
mod status;
mod sticky;
mod store;
mod styles;
mod tall;
mod terminal;
mod text;
mod themes;
mod track;
mod view;
mod visual;
mod watch;
mod words;
mod wrap;
mod yank;

#[cfg(any(test, feature = "fuzzing"))]
#[expect(clippy::panic, reason = "a failed write fails the fuzz target")]
pub mod fuzzing;
#[cfg(feature = "harness")]
pub mod tuitest;

#[cfg(test)]
mod actions_tests;
#[cfg(test)]
mod chips_tests;
#[cfg(test)]
mod cmdline_tests;
#[cfg(test)]
mod columns_tests;
#[cfg(test)]
mod complete_tests;
#[cfg(test)]
mod connective_tests;
#[cfg(test)]
mod dim_press_tests;
#[cfg(test)]
mod filtering_tests;
#[cfg(test)]
mod hints_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod insert_tests;
#[cfg(test)]
mod jumps_tests;
#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod mouse_tests;
#[cfg(test)]
mod moving_tests;
#[cfg(test)]
mod open_tests;
#[cfg(test)]
mod panels_tests;
#[cfg(test)]
mod press_tests;
#[cfg(test)]
mod prompt_tests;
#[cfg(test)]
mod reldate_tests;
#[cfg(test)]
mod retell_tests;
#[cfg(test)]
mod rows_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod sizes_tests;
#[cfg(test)]
mod styles_tests;
#[cfg(test)]
mod tall_tests;
#[cfg(any(test, feature = "fuzzing"))]
#[expect(clippy::panic, reason = "the fixtures fail by panicking")]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the fuzz target takes part of them"),
    expect(
        clippy::disallowed_methods,
        reason = "the fixtures build paths of their own, which are UTF-8"
    )
)]
mod test_util;
#[cfg(test)]
mod text_tests;
#[cfg(test)]
mod track_tests;
#[cfg(test)]
mod under_tests;
#[cfg(test)]
mod visual_tests;
#[cfg(test)]
mod watch_tests;
#[cfg(test)]
mod yank_tests;

pub use deps::{Deps, EditorRun, Now, Opener, Start};
pub use run::{report, run};
pub use terminal::{CrosstermScreen, restore_after_panic};
pub use watch::{Notice, Sink, Watch, Watcher, watch_folders};
