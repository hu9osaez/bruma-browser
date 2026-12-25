//! In which language Bruma speaks in this run, what macOS knows about it, and what is made again when it changes.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{MainThreadOnly, Message};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::language::Language;

use crate::browser::Browser;

/// Where macOS looks for the languages of an app, best first.
const LANGUAGES: &str = "AppleLanguages";

/// `chosen` is what the person decided. A test says which one the system has.
pub fn start(chosen: Option<Language>, of_test: Option<Language>) {
    if chosen.is_some() || of_test.is_some() {
        hide_from_sites();
    }
    wanted(chosen, of_test).speak();
}

fn wanted(chosen: Option<Language>, of_test: Option<Language>) -> Language {
    chosen.or(of_test).unwrap_or_else(|| {
        let preferred = NSLocale::preferredLanguages().into_iter();
        Language::first_of(preferred.map(|language| language.to_string()))
    })
}

/// The ones of the system, whatever Bruma wrote for itself.
fn of_system() -> Option<Retained<AnyObject>> {
    let defaults = NSUserDefaults::standardUserDefaults();
    // SAFETY: the name is a constant of Foundation.
    let all = defaults.persistentDomainForName(unsafe { NSGlobalDomain })?;
    all.objectForKey(&NSString::from_str(LANGUAGES))
}

/// Sites go on hearing the languages of the system. WebKit would tell them the one that Bruma wrote for its panels, but an
/// argument of the run goes before what is written. AppKit has already chosen its own when it reads this.
fn hide_from_sites() {
    let Some(languages) = of_system() else {
        return;
    };
    let defaults = NSUserDefaults::standardUserDefaults();
    // SAFETY: the name is a constant of Foundation, and the key goes with a list of codes.
    unsafe {
        let arguments = defaults.volatileDomainForName(NSArgumentDomain);
        let arguments = NSMutableDictionary::dictionaryWithDictionary(&arguments);
        let key = NSString::from_str(LANGUAGES);
        arguments.setObject_forKey(&languages, ProtocolObject::from_ref(&*key));
        defaults.setVolatileDomain_forName(&arguments, NSArgumentDomain);
    }
}

/// The panels of macOS speak the language of the app, which they only read when it opens.
fn tell_system(chosen: Option<Language>) {
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = &NSString::from_str(LANGUAGES);
    let Some(language) = chosen else {
        return defaults.removeObjectForKey(key);
    };
    let list = NSMutableArray::from_retained_slice(&[NSString::from_str(language.code())]);
    let system = of_system().and_then(|system| system.downcast::<NSArray>().ok());
    for one in system.iter().flatten() {
        if let Ok(one) = one.downcast::<NSString>() {
            list.addObject(&one);
        }
    }
    // SAFETY: a list of codes is what macOS writes there.
    unsafe { defaults.setObject_forKey(Some(&list), key) };
}

impl Browser {
    /// `None` is the one of the system.
    pub fn choose_language(&self, chosen: Option<Language>) {
        self.settings().change(|now| now.language = chosen);
        if !self.is_automated() {
            // Every app of the person reads the same defaults, and a test has to leave them alone.
            hide_from_sites();
            tell_system(chosen);
        }
        let wanted = wanted(chosen, self.system_language());
        if wanted == Language::now() {
            self.settings_changed();
        } else {
            self.speak(wanted);
        }
    }

    /// Closes what goes away by itself, and makes again what stays.
    fn speak(&self, language: Language) {
        self.close_panels();
        language.speak();
        self.bookmarks().kept.change(|tree| {
            tree.name_roots();
            // Their names are not in the file.
            false
        });
        let app = NSApplication::sharedApplication(self.mtm());
        self.fill_menu_bar(&app);
        self.dress_buttons();
        self.address_field().speak();
        self.strip().speak();
        self.draw_inner_again();
        self.say_reading_times();
        self.place_bookmark_bar();
        self.reload_errors();
        self.open_windows_again();
        self.sync();
    }

    fn open_windows_again(&self) {
        let marks = self.bookmarks();
        let usage = self.usage_window().take();
        reopen(
            usage,
            |it| it.window().retain(),
            || {
                self.show_usage();
                self.usage_window().borrow().clone()
            },
        );
        let window = marks.window.take();
        reopen(
            window,
            |it| it.window().retain(),
            || {
                self.show_bookmarks();
                marks.window.borrow().clone()
            },
        );
        let import = marks.import.window.take();
        reopen(
            import,
            |it| it.window().retain(),
            || {
                self.show_import();
                marks.import.window()
            },
        );
        // The last one, because the person is there.
        let settings = self.take_settings_window();
        reopen(
            settings,
            |it| it.window().retain(),
            || {
                self.show_settings();
                self.settings_window()
            },
        );
    }
}

/// Puts a new window where the old one is, if it is open. A closed one is made again when somebody opens it.
fn reopen<T: Message>(
    old: Option<Retained<T>>,
    window: impl Fn(&T) -> Retained<NSWindow>,
    open: impl FnOnce() -> Option<Retained<T>>,
) {
    let Some(old) = old else {
        return;
    };
    let before = window(&old);
    if (before.isVisible() || before.isMiniaturized())
        && let Some(new) = open()
    {
        let new = window(&new);
        let frame = before.frame();
        if new.styleMask().contains(NSWindowStyleMask::Resizable) {
            new.setFrame_display(frame, true);
        } else {
            let top = NSPoint::new(frame.origin.x, frame.origin.y + frame.size.height);
            new.setFrameTopLeftPoint(top);
        }
        before.close();
    }
    // The control that asked for the change can be in it, and AppKit is still using it.
    let _ = Retained::autorelease_ptr(old);
}
