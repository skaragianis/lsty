//! Which keys a line's tags have, in one pass.

use super::line::TokenView;

/// A slot without a tag.
pub(super) const FREE: u32 = u32::MAX;

/// How many slots `tags` tags need: a power of two with half of it or more
/// free, so that a look is short.
pub(super) const fn room(tags: usize) -> usize {
    (2 * tags).next_power_of_two()
}

/// The place in `slots` of `key`: that of the slot `holds` takes, or else
/// a free one.
fn place(slots: &[u32], key: &[u8], holds: impl Fn(usize) -> bool) -> usize {
    let hash = key.iter().fold(0_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x9E37_79B9_7F4A_7C15)
    });
    let mut at = (hash >> 32) as usize;
    loop {
        at &= slots.len() - 1;
        if slots[at] == FREE || holds(slots[at] as usize) {
            return at;
        }
        // An odd step comes to every slot; one from the hash parts keys
        // chosen to meet in a slot.
        at += (hash & 0xffff_ffff) as usize | 1;
    }
}

/// Notes the key of `tag`, a tag of the line `raw`; false when an earlier
/// tag has it. `slots` holds where the first tag of each key starts, and
/// is [`room`] long.
pub(super) fn is_new(
    raw: &[u8],
    slots: &mut [u32],
    tag: &TokenView<'_>,
) -> bool {
    // With the colon, which ends a key and is in none.
    let key = &raw[tag.start..=tag.start + tag.key.len()];
    let at = place(slots, key, |first| raw[first..].starts_with(key));
    let new = slots[at] == FREE;
    if new {
        slots[at] = u32::try_from(tag.start).unwrap_or(FREE);
    }
    new
}

/// A value for each key of some tags.
pub(crate) struct ByKey<'a, T> {
    /// Where in `all` each key is; [`room`] long.
    slots: Vec<u32>,
    all: Vec<(&'a [u8], T)>,
}

impl<'a, T: Default> ByKey<'a, T> {
    pub(crate) fn new(
        tags: impl Iterator<Item = TokenView<'a>> + Clone,
    ) -> Self {
        let mut keys = Self {
            slots: vec![FREE; room(tags.clone().count())],
            all: Vec::new(),
        };
        for tag in tags {
            let at = keys.place(tag.key);
            if keys.slots[at] == FREE {
                keys.slots[at] = u32::try_from(keys.all.len()).unwrap_or(FREE);
                keys.all.push((tag.key, T::default()));
            }
        }
        keys
    }

    pub(crate) fn get_mut(&mut self, key: &[u8]) -> Option<&mut T> {
        let at = self.slots[self.place(key)] as usize;
        self.all.get_mut(at).map(|(_, value)| value)
    }

    pub(crate) fn into_values(self) -> Vec<T> {
        self.all.into_iter().map(|(_, value)| value).collect()
    }

    fn place(&self, key: &[u8]) -> usize {
        place(&self.slots, key, |i| self.all[i].0 == key)
    }
}
