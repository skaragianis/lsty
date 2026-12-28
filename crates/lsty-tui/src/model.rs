//! The model: the list as loaded, the cursor and the status.

use std::{collections::BTreeMap, time::Duration};

use lsty_core::{
    config::{DetailPosition, Warning},
    dates::Clock,
    discover::FileState,
    errs::{self, Clause, Failed, Screen, Source},
    keys::{Action, Category, Fed, Matcher, Mode, Mods, Outcome, Stroke},
    list::{Params, Snapshot, SortField},
    lock::Cancel,
    theme::{Parts, Theme},
    todotxt::File,
};

use crate::{
    again::Again,
    candidates::Sources,
    chips::title_path,
    columns::Natural,
    deps::{Deps, Start},
    filter::Filter,
    filters,
    filters::Refilter,
    focus::{Focus, Keys, WindowOnly},
    hints,
    history::{History, Way},
    insert::Draft,
    layout::shown_detail,
    line::Line,
    live::{self, Live, Watching},
    motion::{Step, View},
    mouse::Pointer,
    msg::{Cmd, Msg, Take},
    output::Output,
    panel::Panel,
    picker::Picker,
    press::opens_field,
    prompt::Kind as PromptKind,
    reldate::Today,
    rows::{self, Context, Inline, Row, Shows},
    said::Said,
    session::Session,
    sticky::Sticky,
    store::Store,
    styles::Styles,
    themes::ThemePicker,
    track::{Moves, Place, Remap},
    visual::Last,
    watch::Sink,
    yank::Yank,
};

const NANOS_PER_MINUTE: i128 = 60_000_000_000;

/// How long a message stays in the status line.
pub(crate) const MESSAGE_LIFE: Duration = Duration::from_secs(2);

/// What a reading took from under the person, which the next key that
/// writes, or `y`, says instead of acting: a refusal owed and the keys
/// typed, two facts, so nothing that ends the keys ends the refusal.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Lost {
    owed: Owed,
    /// The lines of the keys typed so far: lost with those keys. Holds the
    /// count typed, and the lines of it that are still shown and stand in
    /// one run (as a selection narrows at each reading); none when none
    /// are, or when a selection or an open command line holds the keys
    /// and knows them.
    keys: Option<(usize, Vec<Place>)>,
}

/// The refusal a reading left owed.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) enum Owed {
    #[default]
    None,
    /// The selection a reading ended: a prompt the next key opens has no
    /// task; any other key leaves it [`Owed::Seen`].
    Selection,
    /// What the person saw, under the keys lost or a field they opened:
    /// lost through keys that write nothing, until an own write or a new
    /// selection.
    Seen,
}

impl Lost {
    /// What the person saw is lost, with no keys typed.
    pub(crate) fn seen() -> Self {
        Self {
            owed: Owed::Seen,
            keys: None,
        }
    }

    /// Whether nothing is owed and no keys are lost.
    pub(crate) fn is_none(&self) -> bool {
        *self == Self::default()
    }

    /// The refusal owed.
    pub(crate) fn owed(&self) -> Owed {
        self.owed
    }

    /// The count typed and the lines it still holds, when keys were lost.
    pub(crate) fn keys(&self) -> Option<(usize, &[Place])> {
        self.keys
            .as_ref()
            .map(|(count, held)| (*count, held.as_slice()))
    }

    /// Holds the keys typed, lost by a reading.
    pub(crate) fn hold_keys(&mut self, count: usize, held: Vec<Place>) {
        self.keys = Some((count, held));
    }

    /// Ends the keys lost; the refusal owed stays.
    pub(crate) fn end_keys(&mut self) {
        self.keys = None;
    }

    /// Owes a refusal; a selection ended drops the keys it held.
    pub(crate) fn owe(&mut self, owed: Owed) {
        if owed == Owed::Selection {
            self.keys = None;
        }
        self.owed = owed;
    }

    /// The lines of the tasks a press with `count` is about: those the
    /// count typed before a reading still covers, when it covers any.
    pub(crate) fn held(&self, count: usize) -> Option<&[Place]> {
        self.keys()
            .filter(|&(typed, held)| typed == count && !held.is_empty())
            .map(|(_, held)| held)
    }

    /// Whether the keys typed are lost and `count` covers none of what
    /// they held: none was left, or digits came after the reading.
    pub(crate) fn covers_none(&self, count: usize) -> bool {
        self.keys.is_some() && self.held(count).is_none()
    }
}

/// What the window keys go back to.
#[derive(Default)]
pub(crate) struct Windows {
    /// The box focused before this one, by any means, for `<C-w>p`; `None`
    /// at the start. A box hidden since counts as none, read at `<C-w>p`.
    pub(crate) previous: Option<Focus>,
    /// What `<C-w>o` hid, to bring back on its second press.
    pub(crate) only: Option<WindowOnly>,
}

/// The screen of the list, and what it holds between key presses.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent switches of the screen"
)]
pub(crate) struct Model {
    pub(crate) deps: Deps,
    pub(crate) clock: Clock,
    /// The list shown. Replaced only by `install` (with what the files
    /// held) or rebuilt from its own files, so a reading can be compared
    /// with it.
    pub(crate) snap: Snapshot,
    /// The path of the todo file as the list title shows it.
    pub(crate) path: String,
    pub(crate) styles: Styles,
    pub(crate) shows: Shows,
    pub(crate) matchers: BTreeMap<Mode, Matcher>,
    pub(crate) rows: Vec<Row>,
    /// Whether the rows stand in the order of their lines in the files,
    /// as they were built: then a line is found among them by a search.
    pub(crate) ordered: bool,
    /// The order of the rows; `File` is the manual order.
    pub(crate) sort: SortField,
    /// The tasks shown though the view does not match them.
    pub(crate) sticky: Sticky,
    pub(crate) natural: Natural,
    pub(crate) cursor: usize,
    /// The line the selection started on, in VISUAL mode.
    pub(crate) visual: Option<Place>,
    /// The last selection, which `gv` selects again: its two ends followed
    /// from one reading to the next, not by row, and what stood between.
    pub(crate) last_visual: Option<Last>,
    /// The line the cursor was on before each jump, oldest first,
    /// followed from one reading to the next, not by row; `<C-o>` goes
    /// back through them.
    pub(crate) jumps: Vec<Place>,
    /// What a reading took from under the keys typed or the selection.
    pub(crate) lost: Lost,
    pub(crate) top: usize,
    /// The task at the top of the list and the rows of it the list cuts at
    /// the top edge, until the next scroll. `keep_cut` drops it once the
    /// view moves, the cursor reaches the top task or a field opens.
    pub(crate) cut: (usize, usize),
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) message: Said,
    /// The list that a panel key changed and that is not yet refiltered.
    pub(crate) refilter: Refilter,
    /// The list changed by itself and the screen has not shown it yet.
    pub(crate) unseen: bool,
    /// What the writes of this session did, oldest first.
    pub(crate) hist: History,
    /// The last change, for `.`.
    pub(crate) again: Option<Again>,
    pub(crate) sidebar_on: bool,
    /// The place chosen for the detail panel, `None` while it is hidden.
    pub(crate) detail: Option<DetailPosition>,
    pub(crate) overlay: bool,
    pub(crate) focus: Focus,
    /// The terminal reported that it lost focus.
    pub(crate) unfocused: bool,
    pub(crate) last: Focus,
    /// What the window keys go back to.
    pub(crate) windows: Windows,
    pub(crate) panels: [Panel; 3],
    pub(crate) catalog: Vec<filters::Entry>,
    /// The search that was kept.
    pub(crate) search: Filter,
    /// The `list_lines` the config gave, which `0` goes back to.
    pub(crate) configured_lines: u64,
    /// The filter texts before each change to `search`, oldest first, for
    /// `undo_filter` to bring back one at a time.
    pub(crate) filter_undo: Vec<Filter>,
    /// The text line of the status line while it is open.
    pub(crate) line: Option<Line>,
    /// What a command of the `:` line showed, over the list.
    pub(crate) output: Option<Output>,
    /// The links of a task, while the popup asks which to open.
    pub(crate) opening: Option<Picker>,
    /// The themes, while the popup of `:theme` offers them.
    pub(crate) choosing: Option<ThemePicker>,
    /// The theme in use before the `:` line or the popup of `:theme`
    /// showed another.
    pub(crate) previewed: Option<Theme>,
    /// The line being edited in INSERT mode.
    pub(crate) edit: Option<Draft>,
    /// The draft that was thrown away last, which `u` brings back.
    pub(crate) kept: Option<Draft>,
    /// What the popup offers, collected for the reading it was made on.
    pub(crate) sources: Option<Sources>,
    pub(crate) live: Live,
    /// What the mouse has done that later events need.
    pub(crate) pointer: Pointer,
    /// The histories and folds that last between launches.
    pub(crate) session: Session,
    /// Ends a wait for a lock when the program is asked to stop.
    pub(crate) cancel: Cancel,
    /// The last yank, which a paste puts back.
    pub(crate) clip: Option<Yank>,
    warnings: Vec<Warning>,
    shown: usize,
}

impl Model {
    /// [`Model::with_sink`] with a sink that drops every notice.
    #[cfg(any(test, feature = "harness", feature = "fuzzing"))]
    pub(crate) fn new(start: Start, deps: Deps) -> errs::Result<Self> {
        Self::with_sink(start, deps, std::sync::Arc::new(|_| {}))
    }

    /// The model of the list in `start.found`, read once, with the sink
    /// that the watch hands its notices to; the caller turns them into
    /// [`Msg::Notice`]. The watch starts before the files are read, so
    /// that no change between the two goes unseen.
    ///
    /// # Errors
    ///
    /// The clock that is out of range, a lock that is not free in time or
    /// a file that cannot be read.
    #[expect(clippy::too_many_lines, reason = "every field is listed")]
    pub(crate) fn with_sink(
        start: Start,
        deps: Deps,
        sink: Sink,
    ) -> errs::Result<Self> {
        let clock = live::clock_in(&deps.now, &deps.zone)?;
        let cancel = Cancel::new();
        let watch = start.watch.map(|watch| watch(&start.found, sink));
        let snap = live::fetch(&start.found, &deps.config, &clock, &cancel)?;
        let (catalog, more) = filters::catalog(&deps.config);
        let hints = hints::warnings(&deps.config.hints);
        let mut model = Self {
            sidebar_on: deps.config.show_sidebar,
            sort: deps.config.sort,
            detail: shown_detail(&deps.config),
            overlay: false,
            focus: Focus::List,
            unfocused: false,
            last: Focus::Projects,
            windows: Windows::default(),
            panels: Self::new_panels(),
            catalog,
            search: Filter::default(),
            configured_lines: deps.config.list_lines,
            filter_undo: Vec::new(),
            line: None,
            output: None,
            opening: None,
            choosing: None,
            previewed: None,
            edit: None,
            kept: None,
            sources: None,
            shows: Shows::new(&deps.config),
            matchers: matchers(&deps),
            session: Session::new(Store::new(start.state_dir)),
            path: title_path(&start.found.todo, deps.home.as_deref()),
            styles: Styles::new(&deps.theme, deps.profile),
            deps,
            clock,
            live: Live::default(),
            snap,
            pointer: Pointer::default(),
            cancel,
            clip: None,
            rows: Vec::new(),
            ordered: false,
            sticky: Sticky::default(),
            natural: Natural::default(),
            cursor: 0,
            visual: None,
            last_visual: None,
            jumps: Vec::new(),
            lost: Lost::default(),
            top: 0,
            cut: (0, 0),
            width: 0,
            height: 0,
            message: Said::default(),
            refilter: Refilter::default(),
            unseen: false,
            hist: History::default(),
            again: None,
            warnings: [start.warnings, hints, more].concat(),
            shown: 0,
        };
        model.start(watch);
        Ok(model)
    }

    /// The steps after the model exists: the filter it starts with, the
    /// folds, the first rows, the watch and the first warning.
    fn start(&mut self, watch: Option<Watching>) {
        let filtered = self.start_filter();
        self.warnings.extend(filtered);
        self.look_for_copies();
        self.start_folds();
        self.rebuild();
        self.keep_watch(watch);
        if self.message.text().is_none() {
            self.next_warning();
        }
    }

    /// What to do before the first message: wait for the next minute, and
    /// for a launch warning to go.
    pub(crate) fn init(&self) -> Vec<Cmd> {
        let mut cmds = vec![self.next_minute()];
        if self.message.text().is_some() {
            cmds.push(self.life());
        }
        cmds
    }

    /// The timer that clears the message just put up.
    fn life(&self) -> Cmd {
        Cmd::After {
            delay: MESSAGE_LIFE,
            msg: Msg::Expire(self.message.count()),
        }
    }

    /// Handles one message. A message in the status line is cleared after
    /// a while, whatever its tone and whatever put it up, unless a line is
    /// open, where it shows above the line; one the line hid gets its
    /// timer when the line closes.
    pub(crate) fn update(&mut self, msg: Msg) -> Vec<Cmd> {
        if matches!(msg, Msg::Mouse(_)) && !self.deps.config.mouse {
            return Vec::new();
        }
        let input = msg.is_input();
        let said = self.message.count();
        let was_open = self.line.is_some();
        let typing = input && self.before_input();
        self.unseen |= msg.changes_the_list();
        if matches!(msg, Msg::Key(_)) {
            self.pointer.let_go();
        }
        let step = self.refilter.serial;
        self.live.wrote = false;
        self.live.unranged = false;
        self.live.no_op = None;
        let mut cmds = self.acting(msg.take(), |m| m.dispatch(msg));
        self.show_read();
        self.hold_dropped(false);
        self.end_unmaking();
        #[cfg(debug_assertions)]
        {
            // asked as if a step had ended, it finds no more to let go of
            self.hist.ended = true;
            let kept = self.end_unmaking();
            assert!(kept.is_none(), "its step ended: {kept:?}");
        }
        self.note_candidates();
        cmds.extend(self.refilter.timer(step));
        if input {
            self.after_input(typing, said);
        }
        self.show_lead();
        self.drop_peek();
        if self.line.is_none() && self.shows(said, was_open) {
            cmds.push(self.life());
        }
        cmds
    }

    /// Tells whether the message is one the status line has not shown:
    /// a newer one than `said`, or one that waited under a line that
    /// closed.
    fn shows(&self, said: u64, was_open: bool) -> bool {
        self.message.is_new(said)
            || (was_open && self.message.text().is_some())
    }

    /// What comes before a key or a gesture acts. What is typed into a field
    /// or a line reads the new day; a key on the list reads the rows as drawn,
    /// and the new day follows it. Tells which it was.
    fn before_input(&mut self) -> bool {
        let typing = self.edit.is_some() || self.line.is_some();
        if typing {
            self.catch_up_day();
        }
        self.sticky.age();
        typing
    }

    /// What follows a key or a gesture, once it has acted.
    fn after_input(&mut self, typing: bool, said: u64) {
        if !typing {
            self.catch_up_day();
        }
        // The rows go with the message that names them, which this input
        // took down or replaced.
        let new = self.message.text().is_none() || self.message.is_new(said);
        if self.live.wrote || !new {
            return;
        }
        let left = self.release_sticky();
        self.rename_no_op(left);
    }

    /// Drops the rows an earlier input kept in sight, so that the places a
    /// message names stay those of the rows left.
    /// Tells whether a row left.
    pub(crate) fn release_sticky(&mut self) -> bool {
        // A press that says to look again leaves the rows as it found them.
        !self.pointer.pressed()
            && !self.message.looks()
            && self.leave_sticky(None)
    }

    /// Clears the message line before a key or a gesture acts.
    fn clear_message(&mut self) {
        self.message.clear();
    }

    /// Clears the message the timer `said` was set for, unless another
    /// has been put up since.
    fn expire(&mut self, said: u64) {
        if said == self.message.count() {
            self.clear_message();
            self.sticky.age();
            if !self.pointer.pressed() {
                self.leave_sticky(None);
            }
        }
    }

    fn dispatch(&mut self, msg: Msg) -> Vec<Cmd> {
        match msg {
            Msg::Resize(w, h) => {
                self.resize(w, h);
                Vec::new()
            }
            Msg::Key(stroke) => self.feed(stroke),
            Msg::Paste(text) => {
                self.paste(&text);
                Vec::new()
            }
            Msg::Mouse(event) => self.mouse(event),
            Msg::Focus(on) => {
                self.unfocused = !on;
                Vec::new()
            }
            Msg::Minute => self.on_minute(),
            Msg::Expire(said) => {
                self.expire(said);
                Vec::new()
            }
            Msg::Refilter(serial) => {
                if serial == self.refilter.serial {
                    self.flush_refilter();
                }
                Vec::new()
            }
            Msg::Reload => self.reload().into_iter().collect(),
            Msg::Notice(notice) => self.on_notice(notice),
            Msg::Loaded(reading) => self.on_loaded(*reading),
            Msg::Edited(result) => {
                self.unfocused = false;
                if let Err(why) = result {
                    let failed = Failed::Editor;
                    self.alert(Clause::Screen(Screen::Failed(failed, why)));
                }
                Vec::new()
            }
        }
    }

    /// Whether the todo file was there at the last reading.
    pub(crate) fn file_exists(&self) -> bool {
        self.snap.found().state == FileState::Exists
    }

    /// The name of the todo file.
    pub(crate) fn base_name(&self) -> String {
        self.snap
            .found()
            .todo
            .file_name()
            .map_or_default(errs::lossy_path)
    }

    /// Runs a change that an input asks for. A press takes the message
    /// that was on screen down first; one the line hides waits. The next
    /// start warning shows when the input is over: no button held, no
    /// message up and none waiting.
    fn acting<T>(
        &mut self,
        take: Take,
        change: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let held = take == Take::Release && self.pointer.pressed();
        if take == Take::Press && !self.message_waits() {
            self.clear_message();
        }
        let out = change(self);
        if self.over(take, held) {
            self.next_warning();
        }
        out
    }

    /// Whether the input `take` names is over, and the next start warning
    /// is to show: nothing is up, held or waiting.
    fn over(&self, take: Take, held: bool) -> bool {
        let ended = match take {
            Take::Press => true,
            Take::Release => held,
            Take::Leave => false,
        };
        // The warnings left come first: once they are out, an input costs
        // one compare here, not the reads below.
        ended
            && self.shown < self.warnings.len()
            && !self.pointer.pressed()
            && self.message.text().is_none()
            && !self.message_waits()
    }

    fn feed(&mut self, stroke: Stroke) -> Vec<Cmd> {
        let keys = self.keys_to();
        if keys == Keys::Field {
            self.reveal();
            self.edit_press(stroke);
            return Vec::new();
        }
        let Some(fed) = self.fed(keys, stroke) else {
            return Vec::new();
        };
        if let Outcome::Matched {
            action: Action::Quit,
            ..
        } = fed.outcome
        {
            return vec![Cmd::Quit];
        }
        self.route(keys, stroke, fed)
    }

    /// Hands the matched press to what `keys` go to.
    fn route(&mut self, keys: Keys, stroke: Stroke, fed: Fed) -> Vec<Cmd> {
        let lost = self.lost_keys(fed.outcome, keys);
        match keys {
            Keys::Picker => self.picker_keys(stroke, &fed),
            Keys::Theme => {
                self.theme_keys(&fed);
                Vec::new()
            }
            Keys::Output => {
                self.output_keys(&fed);
                Vec::new()
            }
            Keys::Line => self.prompt_keys(fed),
            Keys::List => self.list_keys(fed.outcome, lost),
            Keys::Field => Vec::new(),
        }
    }

    /// Feeds `stroke` to the matcher of `keys`; the keys that close a
    /// candidate strip are matched as [`Action::Close`]. Reveals the
    /// cursor unless the press works on the view.
    fn fed(&mut self, keys: Keys, stroke: Stroke) -> Option<Fed> {
        let mut fed = self.matchers.get_mut(&self.mode_of(keys))?.feed(stroke);
        if self.closes_strip(stroke) {
            let action = Action::Close;
            fed.outcome = Outcome::Matched { action, count: 0 };
        }
        self.keep_stop_window(fed.outcome);
        let on_view = matches!(fed.outcome, Outcome::Matched { action, .. }
            if Step::of(action, 0, 0).is_some_and(Step::works_on_view));
        if !on_view {
            self.reveal();
        }
        Some(fed)
    }

    /// Whether `stroke` is `<C-e>`, which the user did not bind in the
    /// command line, over a command line with candidates.
    fn closes_strip(&self, stroke: Stroke) -> bool {
        stroke == Stroke::char('e').with_mods(Mods::CTRL)
            && self.line.as_ref().is_some_and(|l| l.comp.is_some())
            && !self.deps.keys.users_key(Mode::Command, stroke)
    }

    /// Whether the keys typed before this press were lost: the lines they
    /// were about changed. A press that ends the keys ends that, but a
    /// selection or an open command line carries it on; a press of the
    /// list ends it once it has read the tasks still covered.
    fn lost_keys(&mut self, outcome: Outcome, keys: Keys) -> Lost {
        if matches!(outcome, Outcome::Pending) {
            return Lost::default();
        }
        let lost = self.lost.clone();
        if keys == Keys::List && lost.keys().is_some() {
            return lost;
        }
        self.end_lost_keys();
        lost
    }

    /// Does what the list does with a press; one that would write on lines,
    /// or act on the tasks of keys `lost`, says the list changed instead;
    /// one that opens a field or prompt opens it, and its commit says so.
    /// Any other reads the tasks a count typed before still covers, then
    /// the loss ends.
    fn list_keys(&mut self, outcome: Outcome, lost: Lost) -> Vec<Cmd> {
        let Outcome::Matched { action, count } = outcome else {
            if outcome == Outcome::NoMatch {
                self.end_lost_keys();
            }
            return Vec::new();
        };
        if self.writes_lost(action, count, &lost) {
            if opens_field(action) {
                return self.open_after_loss(action, count, lost);
            }
            self.say_changed();
            return Vec::new();
        }
        let alone = self.visual.is_none() && self.line.is_none();
        let cmds = self.run(action, count);
        if alone {
            self.lost.end_keys();
        }
        cmds
    }

    /// Opens the field or prompt of `action` after keys were `lost`: a
    /// prompt of a count on the lines the count still covers, and one
    /// right after a selection a reading ended on none; its commit says so.
    fn open_after_loss(
        &mut self,
        action: Action,
        count: usize,
        lost: Lost,
    ) -> Vec<Cmd> {
        self.lost = Lost::seen();
        let (held, kind) = match (lost.owed, lost.keys, PromptKind::of(action))
        {
            (Owed::Selection, _, Some(kind)) => (Vec::new(), kind),
            (_, Some((typed, held)), Some(kind)) if self.visual.is_none() => {
                // Digits typed after the reading make no count of it.
                if typed != count {
                    self.say_changed();
                    return Vec::new();
                }
                (held, kind)
            }
            _ => return self.run(action, count),
        };
        // With no task held there is none to refuse: its `<CR>` says why.
        self.open_prompt_on(kind, held.len(), held);
        Vec::new()
    }

    /// Does an action of NORMAL or VISUAL mode. The actions of the other
    /// modes are handled where their mode is, and do nothing here.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "the actions of the other modes have no effect here"
    )]
    #[expect(clippy::too_many_lines, reason = "every action is listed")]
    pub(crate) fn run(&mut self, action: Action, count: usize) -> Vec<Cmd> {
        if let Some(kind) = PromptKind::of(action) {
            self.open_prompt(kind, count);
            return Vec::new();
        }
        match action {
            motion if motion.is_motion() => self.motion(motion, count),
            moves if moves.category() == Category::Windows => {
                self.move_focus(moves);
            }
            Action::ToggleSidebar => self.toggle_sidebar(),
            Action::ToggleDetail => self.toggle_detail(),
            Action::MoreLines => self.more_lines(),
            Action::FewerLines => self.fewer_lines(),
            Action::DefaultLines => self.default_lines(),
            Action::Fold => self.fold(),
            Action::Unfold => self.unfold(),
            Action::ToggleEntry => self.act_on_entry(),
            Action::SelectAndJump => self.select_and_jump(),
            Action::EnterVisual => self.enter_visual(),
            Action::ExitVisual => self.exit_visual(),
            Action::SwapVisual => self.swap_visual(),
            Action::ReselectVisual => self.reselect_visual(),
            Action::JumpBack => self.jump_back(count),
            Action::Search => self.open_search(),
            Action::UndoFilter => self.undo_filter(),
            Action::ClearFilters => self.clear_filters(),
            Action::FilterLikeCursor => self.filter_like_cursor(),
            Action::CommandLine => self.open_command_line(),
            Action::EditDescription
            | Action::EditAppend
            | Action::EditLineStart
            | Action::ChangeDescription => self.open_edit(action),
            Action::InsertBelow => self.open_new(true),
            Action::InsertAbove => self.open_new(false),
            Action::InsertDependent => self.open_dependent(),
            Action::InsertPrerequisite => self.open_prerequisite(),
            Action::CycleSort => self.cycle_sort(),
            Action::MoveTaskDown | Action::MoveTaskUp => {
                self.move_by(action, false, count);
            }
            Action::ToggleStart
            | Action::Stop
            | Action::Wontdo
            | Action::ToggleComplete
            | Action::DueToday
            | Action::CyclePriority
            | Action::CyclePriorityBack => {
                self.act(action, count);
            }
            Action::Delete => return self.delete_tasks(count),
            Action::Yank => return self.yank(count),
            Action::PasteBelow | Action::PasteAbove => {
                return self.paste_tasks(action);
            }
            Action::OpenLink => return self.open_key(count),
            Action::NextLink | Action::PrevLink => self.tab_link(action),
            Action::Help => self.open_help(""),
            Action::Undo => _ = self.step(Way::Undo),
            Action::Redo => _ = self.step(Way::Redo),
            Action::Repeat => return self.repeat(count),
            _ => {}
        }
        Vec::new()
    }

    /// Shows the next config warning, as the message.
    pub(crate) fn next_warning(&mut self) {
        let Some(w) = self.warnings.get(self.shown) else {
            return;
        };
        let (source, words) = (w.source.clone(), w.said.clone());
        self.shown += 1;
        let total = self.warnings.len();
        let of = (total > 1).then_some((self.shown, total));
        self.warn(Clause::Screen(Screen::Warning(source, words, of)));
    }

    /// Lists the rows and the panels again, keeping the cursor row where
    /// it is on the screen.
    pub(crate) fn rebuild(&mut self) {
        let place = self.cursor_place();
        self.rebuild_at(place, self.view_offset());
    }

    /// Whether the wheel has scrolled the cursor row out of the view.
    pub(crate) fn cursor_hidden(&self) -> bool {
        self.edit.is_none()
            && !self.rows.is_empty()
            && !self.sized(|size| size.seen(self.top, self.cursor))
    }

    /// Where the view stays when the rows are listed again: the cursor
    /// row keeps its place in it, or, when the cursor row is out of view,
    /// the view keeps its top. When the view shows the last row it goes
    /// to the new end, so that rows added there come into view. A field
    /// open keeps the view where it is.
    pub(crate) fn view_offset(&self) -> View {
        let at_bottom = self.edit.is_none()
            && self.sized(|size| self.top >= size.last_top());
        if self.cursor_hidden() {
            View::Top(if at_bottom { usize::MAX } else { self.top })
        } else if at_bottom {
            View::Cursor(0)
        } else {
            View::Cursor(self.cursor.saturating_sub(self.top))
        }
    }

    /// Lists the rows and the panels again, with the cursor on the first
    /// row at or after `place` and `offset` rows below the top.
    pub(crate) fn rebuild_at(&mut self, place: Option<Place>, offset: View) {
        self.rebuild_rows();
        self.rebuild_panels();
        self.follow(place, offset);
    }

    /// Lists the rows and the panels again after a filter changed. The
    /// view stays where it is unless the cursor row would leave it.
    pub(crate) fn refresh(&mut self) {
        self.reshow();
        self.rebuild_panels();
        self.scroll_panels();
    }

    /// Lists the rows again for a new search: the projects, contexts and
    /// their counts stay as they are.
    pub(crate) fn reshow(&mut self) {
        let place = self.drawn_cursor();
        self.sticky.clear();
        self.keeping_selection(|m| {
            m.rebuild_rows();
            m.settle_cursor(place);
        });
    }

    /// Lists the rows again.
    pub(crate) fn rebuild_rows(&mut self) {
        let rows = self.build_rows();
        self.list(rows);
    }

    /// Lets go of what goes with the rows, and builds them again to be
    /// listed.
    pub(crate) fn build_rows(&mut self) -> Vec<Row> {
        self.release_matched();
        if let Some(aside) = &mut self.live.stood {
            aside.clear();
        }
        self.cut = (0, 0);
        self.refilter.owed = false;
        if let Some(last) = &mut self.last_visual {
            last.settle(&self.rows, &self.snap);
        }
        let (scope, ctx) = (self.scope(), self.context());
        rows::build(&self.snap, &scope, ctx, self.sort, &self.sticky)
    }

    /// Lists `rows`, in the order of the sort and the lines held.
    pub(crate) fn list(&mut self, rows: Vec<Row>) {
        self.ordered =
            self.sort == SortField::File && self.sticky.keeps_order();
        self.rows = rows;
        self.natural = Natural::of(&self.rows);
        self.reshow_prompt();
    }

    /// Lists the rows of the reading `moves` made, and gives the places of
    /// those before, which are let go of first: the new may need their room.
    pub(crate) fn list_again(&mut self, moves: &Moves<'_>) -> Vec<Place> {
        let old = std::mem::take(&mut self.rows);
        let places = old.iter().map(Row::place).collect();
        drop(old);
        match moves.stands {
            Some(stands) => self.put_aside(stands.source(), &moves.remap),
            None => self.rebuild_rows(),
        }
        places
    }

    /// Lists the rows again without those of the lines a write was to take
    /// out of `file`, which it stopped before: the cursor and the view land as
    /// if they were gone, until [`Self::show_aside`].
    fn put_aside(&mut self, file: Source, remap: &Remap) {
        let mut listed = self.build_rows();
        let left =
            |r: &Row| r.source == file && remap.exact(r.place()).is_none();
        let each = listed.iter().enumerate().filter(|(_, r)| left(r));
        let at: Vec<_> = each.map(|(at, _)| at).collect();
        let mut aside = Vec::with_capacity(at.len());
        let rows = listed.extract_if(.., |r| left(r));
        aside.extend(at.into_iter().zip(rows));
        self.list(listed);
        self.live.stood = Some(aside);
    }

    /// Shows the rows put aside, the cursor on its row of the screen.
    pub(crate) fn show_aside(&mut self, aside: Vec<(usize, Row)>) {
        let (place, view) = (self.cursor_place(), self.view_offset());
        let shown = std::mem::take(&mut self.rows);
        let mut listed = Vec::with_capacity(shown.len() + aside.len());
        let mut shown = shown.into_iter();
        for (at, row) in aside {
            listed.extend(shown.by_ref().take(at - listed.len()));
            listed.push(row);
        }
        listed.extend(shown);
        self.list(listed);
        self.follow(place, view);
    }

    /// Today and the days that count as soon.
    pub(crate) fn today(&self) -> Today {
        Today {
            date: self.clock.today(),
            soon: self.deps.config.upcoming_days,
        }
    }

    /// The parts of a task a field in the making can tell.
    pub(crate) fn typed(&self) -> Parts {
        Parts {
            today: Some(self.today()),
            ..Parts::default()
        }
    }

    pub(crate) fn context(&self) -> Context {
        Context {
            today: self.today(),
            now: self.clock.now(),
            inline: Inline::new(&self.deps.config),
        }
    }

    /// The mode the status line names: what is open decides.
    pub(crate) const fn mode(&self) -> Mode {
        if self.line.is_some() {
            Mode::Command
        } else if self.edit.is_some() {
            Mode::Insert
        } else if self.visual.is_some() {
            Mode::Visual
        } else {
            Mode::Normal
        }
    }

    /// The wait until the next minute of the clock starts.
    fn next_minute(&self) -> Cmd {
        let nanos = (self.deps.now)().as_nanosecond();
        let wait = NANOS_PER_MINUTE - nanos.rem_euclid(NANOS_PER_MINUTE);
        Cmd::After {
            delay: Duration::from_nanos_u128(wait.unsigned_abs()),
            msg: Msg::Minute,
        }
    }

    /// Builds the state of the files again as the options now have it.
    pub(crate) fn derive_again(&mut self) {
        self.derive_again_at(self.clock.clone());
    }

    /// Builds the state of the files again for `clock`.
    fn derive_again_at(&mut self, clock: Clock) {
        // A step of the panels that is owed lists with its own holds first.
        self.flush_refilter();
        // The lines stay, so what leaves the list is told as an outside
        // edit tells it: to the selection and to the keys typed.
        let typed = self.typed_lines();
        let params = Params::new(clock.clone(), &self.deps.config);
        let placeholder = Snapshot::build(
            self.snap.found().clone(),
            File::default(),
            File::default(),
            &params,
        );
        self.keeping_selection(|m| {
            let old = std::mem::replace(&mut m.snap, placeholder);
            let (found, todo, done) = old.into_files();
            m.snap = Snapshot::build(found, todo, done, &params);
            m.clock = clock;
            m.rebuild();
        });
        self.check_typed(typed, None);
    }

    /// The clock now, when the day has changed since the last minute tick
    /// was handled, as after the machine slept.
    pub(crate) fn day_behind(&self) -> Option<Clock> {
        if self.clock.is_today((self.deps.now)()) {
            return None;
        }
        self.clock_now().ok()
    }

    /// Derives the list again when [`Model::day_behind`].
    fn catch_up_day(&mut self) {
        if let Some(clock) = self.day_behind() {
            self.derive_again_at(clock);
        }
    }

    /// Derives the list again for the new time and reads the files.
    fn on_minute(&mut self) -> Vec<Cmd> {
        let mut next = vec![self.next_minute()];
        let Ok(clock) = self.clock_now() else {
            return next;
        };
        self.derive_again_at(clock);
        next.extend(self.read_now());
        next
    }
}

fn matchers(deps: &Deps) -> BTreeMap<Mode, Matcher> {
    Mode::ALL
        .into_iter()
        .map(|mode| {
            let matcher = match mode {
                Mode::Completion => {
                    deps.keys.layered(Mode::Completion, Mode::Insert)
                }
                Mode::Normal
                | Mode::Visual
                | Mode::Insert
                | Mode::Command
                | Mode::Panel
                | Mode::Detail
                | Mode::Help
                | Mode::Picker => deps.keys.matcher(mode),
            };
            (mode, matcher)
        })
        .collect()
}
