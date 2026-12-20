//! The `:` step of the `hints` property that links two tasks to a third in
//! one command.

use super::{
    super::{Side, keys, shown},
    colon_open,
};

/// `:dep` of two rows on a third, the bytes of `at` picking the three, each
/// of those of the todo file not picked yet, the third first: one step that
/// links more than one task to an id. With fewer rows there it presses none.
pub(super) fn both(side: &mut Side, at: [u8; 3], trail: &mut Vec<String>) {
    if colon_open(side, trail) != Some(false) {
        return;
    }
    let mut rows: Vec<_> = shown(&side.model).into_iter().collect();
    rows.retain(|(_, (file, _))| *file == 0);
    rows.sort_unstable();
    if rows.len() < 3 {
        return side.checked("<Esc>", trail);
    }
    let mut pick = |b: u8| rows.remove(usize::from(b) % rows.len());
    let [a, b, on] = at;
    let (on, a, b) = (pick(on), pick(a), pick(b));
    let text = format!("dep {} {} on {}", a.0, b.0, on.0);
    trail.push(format!("{text}<CR>"));
    keys(&mut side.model, &text);
    side.opened = [a, b, on].into_iter().map(|(_, row)| row).collect();
    side.checked("<CR>", trail);
}
