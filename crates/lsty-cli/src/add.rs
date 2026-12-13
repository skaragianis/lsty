//! `lsty add` and `lsty addm`.

use lsty_core::{
    errs::Result,
    ops::{self, AddParams, IdChoice, Place, parse_one},
    todotxt::BREAKS,
};

use crate::{
    commands::{Call, Written},
    parse::{Opt, needs},
};

/// `lsty add`: one task from the joined arguments.
pub(crate) fn add(call: &Call<'_>) -> Result<Written> {
    if call.parsed.args.is_empty() {
        return Err(needs());
    }
    let texts = vec![call.parsed.args.join(" ")];
    add_texts(call, texts)
}

/// `lsty addm`: one task per line of the joined arguments.
pub(crate) fn addm(call: &Call<'_>) -> Result<Written> {
    if call.parsed.args.is_empty() {
        return Err(needs());
    }
    let texts = split_lines(&call.parsed.args.join(" "));
    add_texts(call, texts)
}

/// The lines of `text` that have something other than whitespace.
fn split_lines(text: &str) -> Vec<String> {
    text.split(BREAKS)
        .filter(|line| !line.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

fn add_texts(call: &Call<'_>, texts: Vec<String>) -> Result<Written> {
    let params = add_params(call, texts)?;
    let mut written = call.mutate(|env| ops::add(env, &params))?;
    let outcome = &written.outcome;
    written.output =
        call.print_ids(written.output, outcome.after(), outcome.tasks_after());
    Ok(written)
}

fn add_params(call: &Call<'_>, texts: Vec<String>) -> Result<AddParams> {
    let mut place = placement(call)?;
    let anchor = match &mut place {
        Place::After(anchor) | Place::Before(anchor) => Some(anchor),
        Place::End | Place::Top | Place::Beside { .. } => None,
    };
    let mut blocks = call
        .option(Opt::Blocks)
        .map(|r| parse_one(call.command.name, r))
        .transpose()?;
    call.bind(anchor.into_iter().chain(&mut blocks))?;
    let params = AddParams {
        texts,
        place,
        pri: None,
        date: call.toggle(Opt::Date, Opt::NoDate),
        id: IdChoice::Implied,
        if_absent: call.has(Opt::IfAbsent),
        grants: Vec::new(),
        blocks,
    };
    // `add`'s own refusals (no text, a bad id) come before a bad priority.
    params.check()?;
    let id = id_choice(call, params.texts.len())?;
    let pri = call
        .option(Opt::Pri)
        .filter(|p| !p.is_empty())
        .map(ops::parse_letter)
        .transpose()?;
    Ok(AddParams { pri, id, ..params })
}

fn id_choice(call: &Call<'_>, texts: usize) -> Result<IdChoice> {
    Ok(match call.option(Opt::Id) {
        None if call.has(Opt::PrintId) => IdChoice::Random,
        None => IdChoice::Implied,
        Some("") => IdChoice::Random,
        Some(id) => IdChoice::chosen(id, texts)?,
    })
}

fn placement(call: &Call<'_>) -> Result<Place> {
    if call.has(Opt::Top) {
        return Ok(Place::Top);
    }
    if let Some(r) = call.option(Opt::After) {
        return Ok(Place::After(parse_one(call.command.name, r)?));
    }
    if let Some(r) = call.option(Opt::Before) {
        return Ok(Place::Before(parse_one(call.command.name, r)?));
    }
    Ok(Place::End)
}
