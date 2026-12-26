use std::{fmt, num::NonZeroU32};

/// A task number: the 1-based physical line number in its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Nr(NonZeroU32);

impl Nr {
    /// The NR of line `n`, or `None` for 0.
    pub fn new(n: u32) -> Option<Self> {
        NonZeroU32::new(n).map(Self)
    }

    /// The line number.
    pub const fn get(self) -> u32 {
        self.0.get()
    }

    /// The NR of the line at 0-based `index`, or `None` when it does not
    /// fit.
    pub fn from_index(index: usize) -> Option<Self> {
        let n = u32::try_from(index).ok()?.checked_add(1)?;
        Self::new(n)
    }

    /// The 0-based position of the line: its number minus one.
    pub fn index(self) -> usize {
        self.0.get() as usize - 1
    }
}

impl From<Nr> for i64 {
    fn from(nr: Nr) -> Self {
        nr.0.get().into()
    }
}

impl fmt::Display for Nr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::Nr;

    #[test]
    fn nr_is_never_zero() {
        assert!(Nr::new(0).is_none());
        assert_eq!(Nr::new(12).map(Nr::get), Some(12));
        assert_eq!(Nr::from_index(0), Nr::new(1));
        assert_eq!(Nr::from_index(11).map(Nr::index), Some(11));
        assert_eq!(Nr::from_index(u32::MAX as usize), None);
    }
}
