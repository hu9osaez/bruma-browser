//! What the run makes once, with texts in it. It is made again after Bruma speaks another language.

use std::cell::RefCell;

use bruma_core::language::Language;

pub struct Spoken<T>(RefCell<Option<(Language, T)>>);

impl<T> Default for Spoken<T> {
    fn default() -> Self {
        Self(RefCell::default())
    }
}

impl<T: Clone> Spoken<T> {
    /// `None` until somebody needs it in the language of now.
    pub fn get(&self) -> Option<T> {
        let own = self.0.borrow();
        let (language, own) = own.as_ref()?;
        (*language == Language::current()).then(|| own.clone())
    }

    pub fn get_or_make(&self, new: impl FnOnce() -> T) -> T {
        self.get().unwrap_or_else(|| {
            let new = new();
            // The old one goes away after the borrow, because a view that does can call the browser.
            drop(self.0.replace(Some((Language::current(), new.clone()))));
            new
        })
    }
}
