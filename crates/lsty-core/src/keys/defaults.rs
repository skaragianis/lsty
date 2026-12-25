//! The default keys of every mode.

use super::{Action, Mode};

/// An action and the keys it is bound to, as written.
pub type Entry = (Action, &'static [&'static str]);

/// The default entries of `mode`, in the order they are listed.
pub const fn defaults(mode: Mode) -> &'static [Entry] {
    match mode {
        Mode::Normal => NORMAL,
        Mode::Visual => VISUAL,
        Mode::Insert => INSERT,
        Mode::Completion => COMPLETION,
        Mode::Command => COMMAND,
        Mode::Panel => PANEL,
        Mode::Detail => DETAIL,
        Mode::Help => HELP,
        Mode::Picker => PICKER,
    }
}

/// A table that starts with the motions, which every mode that moves
/// binds the same: a motion added here is bound in all of them.
macro_rules! moving {
    ($($entry:expr),* $(,)?) => {
        &[
            (Action::CursorDown, &["j", "<Down>"]),
            (Action::CursorUp, &["k", "<Up>"]),
            (Action::GoTop, &["gg", "<Home>"]),
            (Action::GoBottom, &["G", "<End>"]),
            (Action::HalfPageDown, &["<C-d>"]),
            (Action::HalfPageUp, &["<C-u>"]),
            (Action::PageDown, &["<C-f>", "<PageDown>"]),
            (Action::PageUp, &["<C-b>", "<PageUp>"]),
            (Action::ScrollDown, &["<C-e>"]),
            (Action::ScrollUp, &["<C-y>"]),
            (Action::CentreView, &["zz"]),
            (Action::TopView, &["zt"]),
            (Action::BottomView, &["zb"]),
            (Action::GoViewTop, &["H"]),
            (Action::GoViewMiddle, &["M"]),
            (Action::GoViewBottom, &["L"]),
            $($entry,)*
        ]
    };
}

/// A table that ends with the editing keys of a line, which INSERT
/// and command mode bind the same: a key added here is bound in both.
macro_rules! editing {
    ($($entry:expr),* $(,)?) => {
        &[
            $($entry,)*
            (Action::CursorLeft, &["<Left>", "<C-b>"]),
            (Action::CursorRight, &["<Right>", "<C-f>"]),
            (Action::WordBack, &["<A-b>", "<C-Left>"]),
            (Action::WordForward, &["<A-f>", "<C-Right>"]),
            (Action::LineStart, &["<Home>", "<C-a>"]),
            (Action::LineEnd, &["<End>", "<C-e>"]),
            (Action::DeleteChar, &["<C-d>"]),
            (Action::DeleteWordBack, &["<C-w>", "<A-BS>"]),
            (Action::DeleteWordForward, &["<A-d>"]),
            (Action::DeleteToStart, &["<C-u>"]),
            (Action::DeleteToEnd, &["<C-k>"]),
        ]
    };
}

const NORMAL: &[Entry] = moving![
    (Action::EditDescription, &["i", "<F2>"]),
    (Action::EditAppend, &["a", "A", "<CR>"]),
    (Action::EditLineStart, &["I"]),
    (Action::ChangeDescription, &["cc", "S"]),
    (Action::InsertBelow, &["n", "o"]),
    (Action::InsertAbove, &["O"]),
    (Action::InsertDependent, &["go"]),
    (Action::InsertPrerequisite, &["gO"]),
    (Action::ToggleStart, &["t"]),
    (Action::Stop, &[]),
    (Action::Wontdo, &["T"]),
    (Action::ToggleComplete, &["x"]),
    (Action::Delete, &["dd", "<Del>"]),
    (Action::Yank, &["yy", "Y"]),
    (Action::PasteBelow, &["p"]),
    (Action::PasteAbove, &["P"]),
    (Action::MoveTaskDown, &["J", "<A-Down>"]),
    (Action::MoveTaskUp, &["K", "<A-Up>"]),
    (Action::CyclePriority, &["<C-a>", "+"]),
    (Action::CyclePriorityBack, &["<C-x>", "-"]),
    (Action::SetDue, &["gd"]),
    (Action::DueToday, &["gD"]),
    (Action::AddTag, &["gt"]),
    (Action::RemoveTag, &["gT"]),
    (Action::OpenLink, &["gx"]),
    (Action::Undo, &["u"]),
    (Action::Redo, &["<C-r>"]),
    (Action::JumpBack, &["<C-o>"]),
    (Action::Repeat, &["."]),
    (Action::Search, &["/"]),
    (Action::UndoFilter, &["<Esc>", "<C-l>", "<C-c>"]),
    (Action::ClearFilters, &["gc"]),
    (Action::FilterLikeCursor, &["*"]),
    (Action::CycleSort, &["s"]),
    (Action::ToggleSidebar, &["zs"]),
    (Action::ToggleDetail, &["zi"]),
    (Action::MoreLines, &[]),
    (Action::FewerLines, &[]),
    (Action::DefaultLines, &["0"]),
    (Action::EnterVisual, &["v", "V"]),
    (Action::ReselectVisual, &["gv"]),
    (Action::FocusLeft, &["<C-w>h", "<C-w><Left>"]),
    (Action::FocusDown, &["<C-w>j", "<C-w><Down>"]),
    (Action::FocusUp, &["<C-w>k", "<C-w><Up>"]),
    (Action::FocusRight, &["<C-w>l", "<C-w><Right>"]),
    (Action::FocusNext, &["<Tab>", "<C-w>w"]),
    (Action::FocusPrev, &["<S-Tab>", "<C-w>W"]),
    (Action::FocusList, &["<C-w>1"]),
    (Action::FocusDetail, &["<C-w>2"]),
    (Action::FocusProjects, &["<C-w>3"]),
    (Action::FocusContexts, &["<C-w>4"]),
    (Action::FocusFilters, &["<C-w>5"]),
    (Action::FocusLast, &["<C-w>p"]),
    (Action::ToggleWindowOnly, &["<C-w>o"]),
    (Action::CommandLine, &[":"]),
    (Action::Help, &["?", "<F1>"]),
    (Action::Quit, &["q", "ZZ", "ZQ", "<C-q>"]),
];

const VISUAL: &[Entry] = moving![
    (Action::ToggleStart, &["t"]),
    (Action::Stop, &[]),
    (Action::Wontdo, &["T"]),
    (Action::ToggleComplete, &["x"]),
    (Action::Delete, &["d", "<Del>"]),
    (Action::Yank, &["y", "Y"]),
    (Action::MoveTaskDown, &["J", "<A-Down>"]),
    (Action::MoveTaskUp, &["K", "<A-Up>"]),
    (Action::CyclePriority, &["<C-a>", "+"]),
    (Action::CyclePriorityBack, &["<C-x>", "-"]),
    (Action::SetDue, &["gd"]),
    (Action::DueToday, &["gD"]),
    (Action::AddTag, &["gt"]),
    (Action::RemoveTag, &["gT"]),
    (Action::MoreLines, &[]),
    (Action::FewerLines, &[]),
    (Action::DefaultLines, &["0"]),
    (Action::SwapVisual, &["o", "O"]),
    (Action::CommandLine, &[":"]),
    (Action::Help, &["?", "<F1>"]),
    (Action::ExitVisual, &["<Esc>", "<C-c>", "v", "V"]),
];

const INSERT: &[Entry] = editing![
    (Action::Commit, &["<CR>", "<Esc>", "<C-c>"]),
    (Action::Cancel, &["<C-g>"]),
    (Action::CursorRowUp, &["<Up>"]),
    (Action::CursorRowDown, &["<Down>"]),
];

const COMPLETION: &[Entry] = &[
    (Action::Accept, &["<Tab>", "<CR>", "<C-y>"]),
    (Action::Close, &["<Esc>", "<C-c>", "<C-e>", "<C-g>"]),
    (Action::Next, &["<C-n>", "<Down>"]),
    (Action::Prev, &["<C-p>", "<Up>"]),
];

const COMMAND: &[Entry] = editing![
    (Action::Execute, &["<CR>"]),
    (Action::Cancel, &["<Esc>", "<C-c>", "<C-g>"]),
    (Action::CompleteNext, &["<Tab>"]),
    (Action::CompletePrev, &["<S-Tab>"]),
    (Action::HistoryPrev, &["<Up>", "<C-p>"]),
    (Action::HistoryNext, &["<Down>", "<C-n>"]),
];

const PANEL: &[Entry] = moving![
    (Action::ToggleEntry, &["x"]),
    (Action::SelectAndJump, &["<CR>"]),
    (Action::Fold, &["h", "<Left>"]),
    (Action::Unfold, &["l", "<Right>"]),
    (Action::FocusLeft, &["<C-w>h", "<C-w><Left>"]),
    (Action::FocusDown, &["<C-w>j", "<C-w><Down>"]),
    (Action::FocusUp, &["<C-w>k", "<C-w><Up>"]),
    (Action::FocusRight, &["<C-w>l", "<C-w><Right>"]),
    (Action::FocusNext, &["<Tab>", "<C-w>w"]),
    (Action::FocusPrev, &["<S-Tab>", "<C-w>W"]),
    (Action::FocusList, &["<C-w>1", "<Esc>", "<C-c>"]),
    (Action::FocusDetail, &["<C-w>2"]),
    (Action::FocusProjects, &["<C-w>3"]),
    (Action::FocusContexts, &["<C-w>4"]),
    (Action::FocusFilters, &["<C-w>5"]),
    (Action::FocusLast, &["<C-w>p"]),
    (Action::ToggleWindowOnly, &["<C-w>o"]),
    (Action::ToggleSidebar, &["zs"]),
    (Action::ToggleDetail, &["zi"]),
    (Action::MoreLines, &[]),
    (Action::FewerLines, &[]),
    (Action::DefaultLines, &["0"]),
    (Action::Search, &["/"]),
    (Action::UndoFilter, &["<C-l>"]),
    (Action::ClearFilters, &["gc"]),
    (Action::CommandLine, &[":"]),
    (Action::Help, &["?", "<F1>"]),
    (Action::Quit, &["q", "ZZ", "ZQ", "<C-q>"]),
];

/// What the panel adds to the normal table or takes from it: the keys of
/// every other action of normal apply there too, but not those that begin
/// or continue one of these keys.
const DETAIL: &[Entry] = &[
    (Action::NextLink, &["<Tab>"]),
    (Action::PrevLink, &["<S-Tab>"]),
    (Action::OpenLink, &["<CR>", "gx"]),
    (Action::FocusList, &["<C-w>1", "<Esc>", "<C-c>"]),
    (Action::CycleSort, &[]),
    (Action::EnterVisual, &[]),
    (Action::FocusRight, &[]),
];

const HELP: &[Entry] = moving![
    (Action::Search, &["/"]),
    (Action::Close, &["<Esc>", "<C-c>", "q", "?", "<F1>"]),
    (Action::Quit, &["<C-q>"]),
];

const PICKER: &[Entry] = moving![
    (Action::Accept, &["<CR>"]),
    (Action::Search, &["/"]),
    (Action::Close, &["<Esc>", "<C-c>", "q"]),
    (Action::Quit, &["<C-q>"]),
];
