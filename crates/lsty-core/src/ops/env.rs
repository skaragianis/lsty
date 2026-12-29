//! What an operation needs from its caller.

use std::{cell::Cell, sync::Arc, time::Duration};

use super::{
    ids::{IdSource, OsIds},
    refs::Target,
    result::Outcome,
    tx::Tx,
};
use crate::{
    config::Config,
    dates::Clock,
    discover::Found,
    errs::{Code, Error, Field, Refusal, Result},
    fsio::{Hooks, OsHooks},
    list::{self, Params, Snapshot},
    lock::Cancel,
};

/// Who is acting: the human, or an agent with a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Actor {
    /// A person at the keyboard.
    Human,
    /// An agent, which writes its name as `owner:`.
    Agent(Owner),
}

impl Actor {
    /// The actor called `owner`; the empty name is the human.
    ///
    /// # Errors
    ///
    /// `invalid_value` when the name has whitespace or a colon.
    pub fn named(owner: &str) -> Result<Self> {
        if owner.is_empty() {
            return Ok(Self::Human);
        }
        if owner.contains(|c: char| c == ':' || c.is_whitespace()) {
            return Err(Error::new(Code::InvalidValue, Refusal::AgentName)
                .with_field("field", Field::Str("owner".to_owned())));
        }
        Ok(Self::Agent(Owner(owner.into())))
    }

    /// The name written as `owner:`; empty for the human.
    pub fn name(&self) -> &str {
        match self {
            Self::Human => "",
            Self::Agent(owner) => owner.as_str(),
        }
    }

    /// Whether the actor is the human.
    pub const fn is_human(&self) -> bool {
        matches!(self, Self::Human)
    }
}

/// The name of an agent: the value of its `owner:` tag, shared by the
/// write that carries it to the hints it gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner(Arc<str>);

impl Owner {
    /// The name.
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

/// A flag that can override a setting of the configuration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Toggle {
    /// Follow the configuration.
    #[default]
    Config,
    /// On, whatever the configuration says.
    On,
    /// Off, whatever the configuration says.
    Off,
}

impl Toggle {
    /// Whether the setting is on, given what the configuration says.
    pub(crate) const fn resolve(self, config: bool) -> bool {
        match self {
            Self::Config => config,
            Self::On => true,
            Self::Off => false,
        }
    }
}

/// What `do` and `wontdo` make of an open line of the done file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unmarked {
    /// Complete it, as a call that names it does.
    #[default]
    Complete,
    /// Pass it over, as a press on tasks does.
    PassOver,
}

/// The todo and done files as a write staged them.
#[cfg(feature = "fuzzing")]
pub(crate) type Staged = [Vec<u8>; 2];

/// What an operation read and staged when it refused with a hint that
/// quotes a line, for a caller that prints the refusal before it lets them
/// go: to make room for a long line, the allocator goes over every small
/// block given back before it. Memory alone: the lock is let go with the
/// refusal.
#[derive(Default)]
pub struct Kept(Cell<Option<Box<Tx>>>);

impl Kept {
    pub(super) fn keep(&self, tx: Tx) {
        self.0.set(Some(Box::new(tx)));
    }
}

/// Everything an operation reads from outside the list: the files, the
/// configuration, the clock and how to wait for the lock.
#[derive(Clone)]
pub struct Env<'a> {
    /// The todo and done files.
    pub found: &'a Found,
    /// The configuration.
    pub config: &'a Config,
    /// The one reading of time for this operation.
    pub clock: &'a Clock,
    /// Who is acting.
    pub actor: Actor,
    /// Whether a missing todo file is an empty one (`--create`).
    pub create: bool,
    /// How long to wait for the lock. It starts as `lock_timeout` of the
    /// configuration, and this field is what the operations use.
    pub timeout: Duration,
    /// Ends the wait for the lock.
    pub cancel: Cancel,
    /// Whether an operation keeps what an undo needs (every line before
    /// and after). It costs a copy of each written file, so it is off
    /// unless the caller undoes.
    pub record_undo: bool,
    /// The points of a write that tests replace.
    pub hooks: &'a dyn Hooks,
    /// Where generated ids come from.
    pub ids: &'a dyn IdSource,
    /// The reading the person's action is aimed from: a line number is one
    /// of its lines, and what it finds under the lock must still be that
    /// line. `None` takes a number as one of the file as it is.
    pub aim: Option<&'a Snapshot>,
    /// The lines of `aim` a selection took, written or not: one that is
    /// not its line now writes nothing.
    pub aimed: &'a [Target],
    /// Whether the operation plans on `aim` alone, without the lock, and
    /// writes nothing: what it would say of the list on screen. Without
    /// `aim` it reads under the lock; it never writes.
    pub dry: bool,
    /// What `do` and `wontdo` make of an open line of the done file.
    pub unmarked: Unmarked,
    /// Where a refusal leaves the lists it read under the lock, so that
    /// the caller can show them and name its tasks by them; and a write
    /// that stopped the lists as it left them, when they can be read.
    pub read_back: Option<&'a Cell<Option<Snapshot>>>,
    /// Where a refusal whose hint quotes a line leaves all it read, which
    /// `read_back` then does not get.
    pub kept: Option<&'a Kept>,
    /// Where a refusal leaves the todo and done files as its write staged
    /// them when it refused, for a check to read the refusal against.
    #[cfg(feature = "fuzzing")]
    pub would_back: Option<&'a Cell<Option<Staged>>>,
    /// Where a write that failed after it replaced a file leaves all it
    /// did: the next write finishes what it did not get to, or only a sync
    /// failed.
    pub stopped: Option<&'a Cell<Option<Outcome>>>,
}

impl<'a> Env<'a> {
    /// What building a list needs: the clock and when a claim is stale.
    pub(crate) fn params(&self) -> Params {
        Params::new(self.clock.clone(), self.config)
    }

    /// Leaves `snap`, the reading a refusal was made on or a stopped write
    /// left, for the caller to show, when it asked for one.
    pub fn give_back(&self, snap: Snapshot) {
        if let Some(slot) = self.read_back {
            slot.set(Some(snap));
        }
    }

    /// Reads both files under shared locks.
    ///
    /// # Errors
    ///
    /// Whatever reading the lists fails with.
    pub fn load(&self) -> Result<Snapshot> {
        list::load(self.found, self.timeout, &self.cancel, &self.params())
    }

    /// An environment for the human, with the lock timeout of the
    /// configuration, no `--create` and the real file system and random ids.
    pub fn new(
        found: &'a Found,
        config: &'a Config,
        clock: &'a Clock,
    ) -> Self {
        Self {
            found,
            config,
            clock,
            actor: Actor::Human,
            create: false,
            timeout: config.lock_timeout,
            record_undo: false,
            cancel: Cancel::new(),
            hooks: &OsHooks,
            ids: &OsIds,
            aim: None,
            aimed: &[],
            dry: false,
            unmarked: Unmarked::Complete,
            read_back: None,
            kept: None,
            #[cfg(feature = "fuzzing")]
            would_back: None,
            stopped: None,
        }
    }
}
