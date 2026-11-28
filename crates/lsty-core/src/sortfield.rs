//! The fields a list is ordered by.

/// What `sort` orders tasks by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortField {
    /// Line number; `manual` is the same.
    #[default]
    File,
    /// Effective priority A to Z, then tasks without one.
    Priority,
    /// Earliest `due:` first, then tasks without a valid one.
    Due,
    /// Oldest creation date first, then tasks without one.
    Created,
    /// The description without regard to case, then by bytes.
    Alpha,
    /// Latest completion date first, a later `ended:` first within one
    /// date, then open tasks; done tasks of both files mix.
    Done,
}

impl SortField {
    /// The values `--sort` accepts, in the order they are listed.
    pub const NAMES: [&'static str; 7] = [
        "manual", "file", "priority", "due", "created", "alpha", "done",
    ];

    /// The field a `--sort` value names, in lower case.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "file" | "manual" => Some(Self::File),
            "priority" => Some(Self::Priority),
            "due" => Some(Self::Due),
            "created" => Some(Self::Created),
            "alpha" => Some(Self::Alpha),
            "done" => Some(Self::Done),
            _ => None,
        }
    }

    /// The spelling in `config.toml`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::File => "manual",
            Self::Priority => "priority",
            Self::Due => "due",
            Self::Created => "created",
            Self::Alpha => "alpha",
            Self::Done => "done",
        }
    }

    /// The name of the field as the TUI's status line shows it.
    pub const fn name(self) -> &'static str {
        if matches!(self, Self::Done) {
            "done, newest first"
        } else {
            self.as_str()
        }
    }
}
