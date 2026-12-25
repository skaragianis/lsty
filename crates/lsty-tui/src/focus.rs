//! Where the keyboard is, and what shows the sidebar.

use lsty_core::{
    config::{
        DetailPosition,
        DetailPosition::{Bottom, Right},
    },
    errs::Before,
    keys::{Action, Mode},
};

use crate::{line::LineKind, model::Model, sidebar::FILTERS, text::scrolled};

/// Where the keyboard is: the list, a panel of the sidebar or the detail
/// panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Focus {
    List,
    Projects,
    Contexts,
    Filters,
    Detail,
}

/// The sidebar and the list by position.
const ORDER: [Focus; 4] = [
    Focus::List,
    Focus::Projects,
    Focus::Contexts,
    Focus::Filters,
];

/// The places in the order that Tab visits them.
const RING: [Focus; 5] = [
    Focus::List,
    Focus::Detail,
    Focus::Projects,
    Focus::Contexts,
    Focus::Filters,
];

/// What `<C-w>o` hid, to bring back exactly on its second press.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WindowOnly {
    sidebar_on: bool,
    overlay: bool,
    detail: Option<DetailPosition>,
}

impl Focus {
    fn position(self) -> usize {
        self as usize
    }

    fn at(position: usize) -> Self {
        ORDER[position % ORDER.len()]
    }

    /// The index of the sidebar panel, `None` for the list and the
    /// detail panel.
    pub(crate) fn panel(self) -> Option<usize> {
        match self {
            Self::List | Self::Detail => None,
            Self::Projects | Self::Contexts | Self::Filters => {
                self.position().checked_sub(1)
            }
        }
    }

    /// The focus on sidebar panel `panel`.
    pub(crate) fn of_panel(panel: usize) -> Self {
        Self::at(panel + 1)
    }
}

/// The part of the screen that has the keys.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keys {
    /// The popup of links to open.
    Picker,
    /// The theme chooser.
    Theme,
    /// The output view, or the help.
    Output,
    /// The prompt line.
    Line,
    /// The field of a task being written.
    Field,
    /// The list and its panels.
    List,
}

impl Model {
    /// The part that has the keys now.
    pub(crate) fn keys_to(&self) -> Keys {
        if self.opening.is_some() {
            Keys::Picker
        } else if self.choosing.is_some() {
            Keys::Theme
        } else if self.output.is_some() {
            Keys::Output
        } else if self.line.is_some() {
            Keys::Line
        } else if self.edit.is_some() {
            Keys::Field
        } else {
            Keys::List
        }
    }

    /// Whether the `:` line is open.
    pub(crate) fn on_colon(&self) -> bool {
        let kind = self.line.as_ref().map(|l| &l.kind);
        matches!(kind, Some(LineKind::Command))
    }

    /// The keys that lead from here to where a command a message names runs
    /// as printed: with the selection when it is `aimed` at that, else in
    /// NORMAL. The `<Esc>` of a panel gives the list the focus, that of a
    /// prompt the part it was opened from, that of the `:` line ends VISUAL.
    pub(crate) fn keys_before(&self, aimed: bool) -> Before {
        let panel = usize::from(self.focus != Focus::List);
        let selected = self.visual.is_some() && !aimed;
        let ends = usize::from(selected) * (1 + panel);
        match self.keys_to() {
            Keys::List => Before::Esc(ends),
            Keys::Line if !self.on_colon() => Before::Esc(1 + ends),
            Keys::Line if aimed => Before::EscGv,
            Keys::Line => Before::Esc(1),
            Keys::Field => Before::Discard,
            // no write is refused under these
            Keys::Picker | Keys::Theme | Keys::Output => Before::Esc(1 + ends),
        }
    }

    /// The key table that applies now.
    pub(crate) fn key_mode(&self) -> Mode {
        self.mode_of(self.keys_to())
    }

    /// The key table of the part that has the keys.
    pub(crate) fn mode_of(&self, keys: Keys) -> Mode {
        match keys {
            Keys::Theme if self.typing_theme() => Mode::Command,
            Keys::Picker | Keys::Theme => Mode::Picker,
            Keys::Output if self.typing_help() => Mode::Command,
            Keys::Output => Mode::Help,
            Keys::Line => Mode::Command,
            Keys::Field if self.popup().is_some() => Mode::Completion,
            Keys::Field => Mode::Insert,
            Keys::List => match self.focus {
                Focus::List => self.mode(),
                Focus::Detail => Mode::Detail,
                Focus::Projects | Focus::Contexts | Focus::Filters => {
                    Mode::Panel
                }
            },
        }
    }

    /// Does one of the actions that move the focus.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "only the focus actions get here"
    )]
    pub(crate) fn move_focus(&mut self, action: Action) {
        match action {
            Action::FocusNext => self.ring_step(false),
            Action::FocusPrev => self.ring_step(true),
            Action::FocusLast if self.focus_after(action).is_none() => {
                self.refused(action, 1);
            }
            Action::ToggleWindowOnly => self.toggle_window_only(),
            other => {
                if let Some(to) = self.focus_after(other) {
                    self.set_focus(to);
                }
            }
        }
    }

    /// Where a focus action other than Tab's moves the focus, when it does.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "only the focus actions get here"
    )]
    pub(crate) fn focus_after(&self, action: Action) -> Option<Focus> {
        if action == Action::FocusLast {
            return self
                .windows
                .previous
                .filter(|&f| f != self.focus && self.is_shown(f));
        }
        let to = match action {
            Action::FocusLeft
                if self.focus == Focus::Detail && !self.detail_below() =>
            {
                Focus::List
            }
            Action::FocusLeft => self.last,
            Action::FocusRight if self.focus == Focus::List => {
                (!self.detail_below()).then_some(Focus::Detail)?
            }
            Action::FocusList | Action::FocusRight => Focus::List,
            Action::FocusDetail => Focus::Detail,
            Action::FocusDown => self.step_focus(true)?,
            Action::FocusUp => self.step_focus(false)?,
            Action::FocusProjects => Focus::Projects,
            Action::FocusContexts => Focus::Contexts,
            Action::FocusFilters => Focus::Filters,
            _ => return None,
        };
        self.can_focus(to).then_some(to)
    }

    /// Moves to the next or previous place of the ring that Tab walks,
    /// skipping the detail panel when it is not shown. Entering the
    /// detail panel selects its first link, or its last going back.
    pub(crate) fn ring_step(&mut self, back: bool) {
        let mut at = RING.iter().position(|&f| f == self.focus).unwrap_or(0);
        let to = loop {
            at = (at + if back { RING.len() - 1 } else { 1 }) % RING.len();
            if RING[at] != Focus::Detail || self.detail_shown() {
                break RING[at];
            }
        };
        self.set_focus(to);
        if to == Focus::Detail {
            let last = self.cursor_links().len().saturating_sub(1);
            self.show_link(if back { last } else { 0 });
        }
    }

    /// Whether the detail panel is under the list, not beside it.
    fn detail_below(&self) -> bool {
        self.geometry(self.dims()).below
    }

    /// The next or previous panel of the sidebar, within it; between the
    /// list and a detail panel under it.
    fn step_focus(&self, down: bool) -> Option<Focus> {
        let Some(panel) = self.focus.panel() else {
            let to = if down { Focus::Detail } else { Focus::List };
            return self.detail_below().then_some(to);
        };
        let to = if down {
            (panel + 1).min(FILTERS)
        } else {
            panel.saturating_sub(1)
        };
        Some(Focus::of_panel(to))
    }

    /// Whether the focus can go to `to`: elsewhere, and where it shows.
    fn can_focus(&self, to: Focus) -> bool {
        to != self.focus && (to != Focus::Detail || self.detail_shown())
    }

    /// Whether `to` is on the screen now: the list always is, the detail
    /// panel and the sidebar panels only while shown.
    fn is_shown(&self, to: Focus) -> bool {
        match to {
            Focus::List => true,
            Focus::Detail => self.detail_shown(),
            Focus::Projects | Focus::Contexts | Focus::Filters => {
                self.sidebar_shown()
            }
        }
    }

    pub(crate) fn set_focus(&mut self, to: Focus) {
        if !self.can_focus(to) {
            return;
        }
        self.windows.previous = Some(self.focus);
        match to {
            Focus::List | Focus::Detail => self.overlay = false,
            Focus::Projects | Focus::Contexts | Focus::Filters => {
                self.last = to;
                self.overlay = self.overlay || !self.docked();
            }
        }
        self.focus = to;
        self.relayout();
    }

    /// `zs`: hides the sidebar, or shows it beside the list, or over it
    /// where it does not fit.
    pub(crate) fn toggle_sidebar(&mut self) {
        if self.sidebar_shown() {
            self.overlay = false;
            self.sidebar_on = self.sidebar_on && !self.roomy();
        } else if self.roomy() {
            self.sidebar_on = true;
        } else {
            self.overlay = true;
        }
        self.relayout();
        if self.sidebar_shown() {
            self.windows.only = None;
        }
    }

    /// `zi`: moves the detail panel from the place it is drawn at to the
    /// next one that has room, starting at `detail_position` and ending
    /// hidden.
    pub(crate) fn toggle_detail(&mut self) {
        let first = self.deps.config.detail_position;
        let order = [first, if first == Right { Bottom } else { Right }];
        let at = self
            .detail_place()
            .map_or(0, |now| 1 + usize::from(now != first));
        self.detail = order[at..].iter().copied().find(|&place| {
            self.detail = Some(place);
            self.detail_place() == Some(place)
        });
        self.relayout();
        if self.detail_shown() {
            self.windows.only = None;
        }
    }

    /// `<C-w>o`: hides the sidebar and the detail panel, keeping the list,
    /// and focuses it; a second press brings back exactly what it hid.
    /// Showing either box again by its own key (`zs`, `zi`) forgets what
    /// `<C-w>o` hid.
    pub(crate) fn toggle_window_only(&mut self) {
        if let Some(hidden) = self.windows.only.take() {
            self.sidebar_on = hidden.sidebar_on;
            self.overlay = hidden.overlay;
            self.detail = hidden.detail;
        } else if self.sidebar_shown() || self.detail_shown() {
            self.windows.only = Some(WindowOnly {
                sidebar_on: self.sidebar_on,
                overlay: self.overlay,
                detail: self.detail,
            });
            self.sidebar_on = false;
            self.overlay = false;
            self.detail = None;
            self.set_focus(Focus::List);
        } else {
            return;
        }
        self.relayout();
    }

    /// Whether `<C-w>o` would hide a box, or bring one back.
    pub(crate) fn can_window_only(&self) -> bool {
        self.sidebar_shown()
            || self.detail_shown()
            || self.windows.only.is_some()
    }

    /// The screen lines a task may take in the list: `set`, or fewer when the
    /// list shows fewer.
    fn lines_up_to(&self, set: u64) -> usize {
        let set = usize::try_from(set).unwrap_or(usize::MAX);
        set.min(self.pane_rows().max(1))
    }

    /// The screen lines a task may take in the list.
    pub(crate) fn list_lines(&self) -> usize {
        self.lines_up_to(self.deps.config.list_lines)
    }

    /// The screen lines the longest task takes: `list_lines`, or fewer when no
    /// task needs that many.
    pub(crate) fn lines_shown(&self) -> usize {
        self.list_lines().min(self.spread().most())
    }

    /// Whether a task needs a screen line more than `list_lines` and the
    /// list has room for it.
    pub(crate) fn can_add_line(&self) -> bool {
        self.list_lines() < self.spread().most().min(self.pane_rows())
    }

    /// Whether `0` changes the screen lines a task may take: it does when they
    /// are not the `list_lines` of the config, even where the list is too
    /// short to show it.
    pub(crate) fn can_default_lines(&self) -> bool {
        self.deps.config.list_lines != self.configured_lines
    }

    /// A task may take `lines` screen lines. The cursor row stays on its
    /// line of the list when the list had it in view, the task at the top
    /// cut if need be, until the next scroll.
    fn set_list_lines(&mut self, lines: u64) {
        let seen = self.edit.is_none()
            && !self.rows.is_empty()
            && !self.cursor_hidden();
        let line = self.sized(|size| {
            let above: usize =
                (self.top..self.cursor).map(|i| size.height(i)).sum();
            above.saturating_sub(size.cut.1)
        });
        self.deps.config.list_lines = lines;
        if seen {
            let at = self.cursor;
            let (top, skip) = self.sized(|size| size.anchored(at, line));
            self.top = top;
            self.cut = (top, skip);
        } else {
            self.scroll();
        }
    }

    /// `more_lines`: a task may take one more screen line, while one needs it.
    pub(crate) fn more_lines(&mut self) {
        if self.can_add_line() {
            self.set_list_lines(self.deps.config.list_lines + 1);
        }
    }

    /// `0`: a task may take the screen lines of the config again.
    pub(crate) fn default_lines(&mut self) {
        if self.can_default_lines() {
            self.set_list_lines(self.configured_lines);
        }
    }

    /// `fewer_lines`: a task may take one screen line fewer than the longest
    /// takes.
    pub(crate) fn fewer_lines(&mut self) {
        let shown = self.lines_shown();
        if shown > 1 {
            self.set_list_lines(shown as u64 - 1);
        }
    }

    /// Takes the new size of the terminal. An overlay moves beside the
    /// list once there is room.
    pub(crate) fn resize(&mut self, width: u16, height: u16) {
        let away = self.cursor_hidden().then_some(self.top);
        let rows = self.panel_rows();
        let tops: Vec<_> = (self.panels.iter().zip(rows))
            .map(|(p, rows)| (!p.seen(rows)).then_some(p.top))
            .collect();
        self.width = width;
        self.height = height;
        if self.overlay && self.roomy() {
            self.sidebar_on = true;
            self.overlay = false;
        }
        self.relayout();
        if let Some(top) = away {
            self.keep_top(top);
        }
        let rows = self.panel_rows();
        for ((panel, top), rows) in self.panels.iter_mut().zip(tops).zip(rows)
        {
            if let Some(top) = top {
                panel.top = scrolled(top, 0, panel.entries.len(), rows);
            }
        }
    }

    /// Brings the views in line with the size and with what is shown.
    pub(crate) fn relayout(&mut self) {
        self.settle_focus();
        if self.focus == Focus::Detail {
            self.show_link(self.detail_link());
        }
        self.scroll();
        self.scroll_panels();
    }

    /// Gives the keyboard back to the list when its panel is not shown.
    pub(crate) fn settle_focus(&mut self) {
        let gone = match self.focus {
            Focus::List => false,
            Focus::Detail => !self.detail_shown(),
            Focus::Projects | Focus::Contexts | Focus::Filters => {
                !self.sidebar_shown()
            }
        };
        if gone {
            self.windows.previous = Some(self.focus);
            self.focus = Focus::List;
        }
    }
}
