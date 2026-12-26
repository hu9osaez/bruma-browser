//! What can outlive a tab. Everything that writes to the disk about a tab takes a `Lasting`, and a private tab has no way
//! to make one, so a new way to save cannot forget about them.

use std::ops::Deref;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Privacy {
    Normal,
    /// Nothing of the tab lasts longer than the private tabs.
    Private,
}

/// Something that may go to the disk.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lasting<T>(T);

impl Privacy {
    /// Lets `what` go to the disk when a normal tab says it. `None` for a private tab.
    pub fn lasting<T>(self, what: T) -> Option<Lasting<T>> {
        match self {
            Self::Normal => Some(Lasting(what)),
            Self::Private => None,
        }
    }
}

impl<T> Lasting<T> {
    /// For what was read from the disk. Never for something that a tab says.
    pub fn was_kept(what: T) -> Self {
        Self(what)
    }

    pub fn map<U>(self, change: impl FnOnce(T) -> U) -> Lasting<U> {
        Lasting(change(self.0))
    }

    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> Deref for Lasting<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_normal_tab_has_something_that_lasts() {
        assert_eq!(*Privacy::Normal.lasting(1).unwrap(), 1);
        assert_eq!(Privacy::Private.lasting(1), None);
    }
}
