//! Who is acting: `--human`, `--owner`, `$LSTY_OWNER`, and the refusal of
//! a write that does not say.

use lsty_core::{
    Vars,
    errs::{Code, Error, Fail, Field, Msg, Refusal, Result, Words},
    ops::Actor,
};

use crate::{
    commands::Command,
    parse::{Opt, Opts},
};

/// The variable that names the agent.
const OWNER_VAR: &str = "LSTY_OWNER";

/// Decides the actor of one command and refuses a write that has no
/// identity and no terminal. `stdin_tty` is whether stdin is a terminal,
/// after `LSTY_NONINTERACTIVE`.
///
/// # Errors
///
/// `invalid_value` for a bad name, `no_identity` for a refused write.
pub(crate) fn identify(
    command: &Command,
    opts: &Opts,
    vars: &Vars<'_>,
    stdin_tty: bool,
) -> Result<Actor> {
    let actor = actor(opts, vars)?;
    require(command, opts, &actor, stdin_tty)?;
    Ok(actor)
}

fn actor(opts: &Opts, vars: &Vars<'_>) -> Result<Actor> {
    if opts.has(Opt::Human) {
        return Ok(Actor::Human);
    }
    if let Some(name) = opts.first(Opt::Owner) {
        if name.is_empty() {
            return Err(invalid_owner(Refusal::EmptyAgentName));
        }
        return Actor::named(name);
    }
    match vars(OWNER_VAR) {
        None => Ok(Actor::Human),
        Some(value) => match value.to_str() {
            Some(name) => Actor::named(name),
            None => Err(invalid_owner(Refusal::AgentNameNotUtf8)),
        },
    }
}

fn invalid_owner(failed: impl Into<Msg>) -> Error {
    Error::new(Code::InvalidValue, failed)
        .with_field("field", Field::Str("owner".to_owned()))
}

fn require(
    command: &Command,
    opts: &Opts,
    actor: &Actor,
    stdin_tty: bool,
) -> Result<()> {
    if !actor.is_human() {
        return Ok(());
    }
    refuse_start(opts)?;
    if command.writes && !opts.has(Opt::Human) && !stdin_tty {
        return Err(no_identity(Refusal::WhoActs.into(), Words::OwnerOrHuman));
    }
    Ok(())
}

/// Refuses `next --start`, which always needs a name, for a caller that
/// has none.
pub(crate) fn refuse_start(opts: &Opts) -> Result<()> {
    if opts.has(Opt::Start) {
        let failed = Refusal::StartNeedsIdentity.into();
        return Err(no_identity(failed, Words::OwnerPerWorker));
    }
    Ok(())
}

fn no_identity(failed: Fail, hint: Words) -> Error {
    Error::new(Code::NoIdentity, failed).with_hint(hint)
}
