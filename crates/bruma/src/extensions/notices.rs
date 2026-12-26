//! The notifications of extensions: which ones are open, how a person reads them, and what the person does with them.
//!
//! macOS shows them and keeps none of what an extension needs to know, so that is here. Nothing of macOS is touched, and
//! nobody is asked for permission, until an extension notifies for the first time. An automated run never touches it.

use std::cell::{Cell, OnceCell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use block2::{DynBlock, RcBlock};
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, ProtocolObject};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
};
use objc2_foundation::*;
use objc2_user_notifications::*;
use serde_json::{Value, json};

use bruma_core::language;
use bruma_extensions::package::{Id, Package};

use crate::browser::Browser;
use crate::extensions::bridge::{Answer, Options};
use crate::page::tab::EXTENSION_SCHEME;

/// As many as Chrome shows.
const MOST_BUTTONS: usize = 2;
const MOST_ITEMS: usize = 10;
/// The letters of each text. macOS shows far fewer.
const MOST_TEXT: usize = 1000;
/// The letters of the name that an extension gives to one, as in Chrome.
const MOST_NAME: usize = 500;
/// How many an extension has open. Each new one makes macOS learn the buttons of all of them.
const MOST_OPEN: usize = 50;
/// How many events wait for an extension that does not take them.
const MOST_EVENTS: usize = 100;

pub struct Notices {
    open: RefCell<Vec<Open>>,
    /// What the extensions have not heard yet.
    events: RefCell<Vec<Event>>,
    /// The number of the last event.
    last: Cell<u64>,
    /// Empty until the first notice.
    system: OnceCell<System>,
    asked: Cell<bool>,
    automated: bool,
}

struct Open {
    extension: Id,
    /// The name that the extension gave it.
    id: String,
    options: Options,
}

struct Event {
    extension: Id,
    number: u64,
    name: &'static str,
    given: Value,
}

/// What a person reads.
#[derive(Debug, PartialEq)]
struct Notice {
    title: String,
    /// The extension, because the title is what it wants.
    from: String,
    body: String,
    buttons: Vec<String>,
    /// A file of the package.
    icon: Option<String>,
    is_silent: bool,
}

/// What a person does with a notice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Notice,
    Button(usize),
    Close,
}

impl Notice {
    fn new(options: &Options, package: &Package) -> Self {
        let text = |value: &Value| value.as_str().unwrap_or_default().trim().to_string();
        let option = |key: &str| options.get(key).map(text).unwrap_or_default();
        let list = |key: &str| options.get(key).and_then(Value::as_array).cloned();
        let items = list("items").unwrap_or_default().into_iter();
        let items =
            items.map(|item| format!("{} {}", text(&item["title"]), text(&item["message"])));
        let progress = options.get("progress").and_then(Value::as_u64);
        let lines = [option("message")]
            .into_iter()
            .chain(items)
            .chain([option("contextMessage")])
            .chain(progress.map(language::percent))
            .filter(|line| !line.trim().is_empty());
        let buttons = list("buttons").unwrap_or_default().into_iter();
        let title = option("title");
        let has_title = !title.is_empty();
        Self {
            title: if has_title {
                title
            } else {
                package.name.clone()
            },
            from: if has_title {
                package.name.clone()
            } else {
                String::new()
            },
            body: lines.collect::<Vec<_>>().join("\n"),
            buttons: buttons
                .take(MOST_BUTTONS)
                .map(|button| text(&button["title"]))
                .collect(),
            icon: own_file(&option("iconUrl"), &package.id).or_else(|| package.icon.clone()),
            is_silent: options.get("silent") == Some(&true.into()),
        }
    }
}

/// What a person reads of `options`, and no more than somebody could read. An extension can send anything.
fn useful(options: &Options) -> Options {
    let short = |value: &Value| -> String {
        let text = value.as_str().unwrap_or_default().chars();
        text.take(MOST_TEXT).collect()
    };
    let list = |value: &Value, most: usize| -> Value {
        let all = value.as_array().into_iter().flatten().take(most);
        all.map(|one| json!({ "title": short(&one["title"]), "message": short(&one["message"]) }))
            .collect()
    };
    let known = options.iter().filter_map(|(name, value)| {
        let value = match &**name {
            "title" | "message" | "contextMessage" | "iconUrl" => short(value).into(),
            "items" => list(value, MOST_ITEMS),
            "buttons" => list(value, MOST_BUTTONS),
            "progress" => value.as_u64().into(),
            "silent" => value.as_bool().into(),
            _ => return None,
        };
        Some((name.clone(), value))
    });
    known.collect()
}

/// The file of the package that is at `url`.
fn own_file(url: &str, id: &Id) -> Option<String> {
    let path = url.strip_prefix(&format!("{EXTENSION_SCHEME}://{}/", id.as_str()))?;
    let path = path.split(['?', '#']).next()?;
    bruma_extensions::package::is_inside(path).then(|| path.into())
}

/// The name of a notice for macOS, which has all of them together.
fn key(extension: &Id, id: &str) -> String {
    format!("{}/{id}", extension.as_str())
}

fn from_key(key: &str) -> Option<(Id, &str)> {
    let (extension, id) = key.split_once('/')?;
    Some((Id::parse(extension)?, id))
}

impl Notices {
    pub fn new(automated: bool) -> Self {
        Self {
            open: RefCell::default(),
            events: RefCell::default(),
            last: Cell::default(),
            system: OnceCell::new(),
            asked: Cell::default(),
            automated,
        }
    }

    fn has(&self, extension: &Id, id: &str) -> bool {
        let open = self.open.borrow();
        open.iter()
            .any(|one| one.extension == *extension && one.id == id)
    }

    fn options(&self, extension: &Id, id: &str) -> Option<Options> {
        let open = self.open.borrow();
        let one = open
            .iter()
            .find(|one| one.extension == *extension && one.id == id)?;
        Some(one.options.clone())
    }

    fn put(&self, extension: &Id, id: &str, options: Options) {
        let mut open = self.open.borrow_mut();
        open.retain(|one| one.extension != *extension || one.id != id);
        open.push(Open {
            extension: extension.clone(),
            id: id.into(),
            options,
        });
    }

    fn take(&self, extension: &Id, id: &str) -> bool {
        let mut open = self.open.borrow_mut();
        let before = open.len();
        open.retain(|one| one.extension != *extension || one.id != id);
        open.len() < before
    }

    fn add_event(&self, extension: &Id, name: &'static str, given: Value) {
        self.last.set(self.last.get() + 1);
        let mut events = self.events.borrow_mut();
        let mut own = events.iter().enumerate();
        let oldest = own.find(|(_, event)| event.extension == *extension);
        let count = 1 + own
            .filter(|(_, event)| event.extension == *extension)
            .count();
        if let Some((oldest, _)) = oldest.filter(|_| count >= MOST_EVENTS) {
            events.remove(oldest);
        }
        events.push(Event {
            extension: extension.clone(),
            number: self.last.get(),
            name,
            given,
        });
    }

    fn events_of(&self, extension: &Id) -> Vec<Value> {
        let events = self.events.borrow();
        let own = events.iter().filter(|event| event.extension == *extension);
        own.map(|event| json!({ "number": event.number, "name": event.name, "given": event.given }))
            .collect()
    }

    /// The one that nobody changed for longest, when the extension has too many.
    fn one_too_many(&self, extension: &Id) -> Option<String> {
        let open = self.open.borrow();
        let mut own = open.iter().filter(|one| one.extension == *extension);
        let oldest = own.next()?;
        (own.count() >= MOST_OPEN).then(|| oldest.id.clone())
    }

    /// Lets go of everything of an extension, which hears nothing.
    fn forget(&self, extension: &Id) {
        let mut keys = Vec::new();
        self.open.borrow_mut().retain(|one| {
            let stays = one.extension != *extension;
            if !stays {
                keys.push(key(&one.extension, &one.id));
            }
            stays
        });
        self.events
            .borrow_mut()
            .retain(|event| event.extension != *extension);
        self.remove(&keys);
    }

    /// What they would do in the next run is not known any more.
    pub fn end(&self) {
        let open = self.open.take();
        let keys: Vec<_> = open
            .iter()
            .map(|one| key(&one.extension, &one.id))
            .collect();
        self.remove(&keys);
    }

    fn remove(&self, keys: &[String]) {
        if let Some(system) = self.system.get().filter(|_| !keys.is_empty()) {
            let keys: Retained<NSArray<_>> =
                keys.iter().map(|key| NSString::from_str(key)).collect();
            system
                .center
                .removeDeliveredNotificationsWithIdentifiers(&keys);
        }
    }

    /// Nothing when there is no notification centre: in an automated run, or outside of an app.
    fn system(&self, browser: &Browser) -> Option<&System> {
        let is_app = || NSBundle::mainBundle().bundleIdentifier().is_some();
        let can = !self.automated && (self.system.get().is_some() || is_app());
        can.then(|| self.system.get_or_init(|| System::new(browser)))
    }
}

/// What a notice gets from macOS.
struct System {
    center: Retained<UNUserNotificationCenter>,
    /// The centre does not hold it.
    _listener: Retained<Listener>,
}

impl System {
    fn new(browser: &Browser) -> Self {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let browser = MainThreadBound::new(browser.retain(), browser.mtm());
        let listener = Listener::alloc().set_ivars(Arc::new(browser));
        // SAFETY: the signature of NSObject's initializer.
        let listener: Retained<Listener> = unsafe { msg_send![super(listener), init] };
        center.setDelegate(Some(ProtocolObject::from_ref(&*listener)));
        Self {
            center,
            _listener: listener,
        }
    }

    /// macOS asks the person the first time, and from then on it answers alone.
    fn show(&self, browser: &Browser, key: String, request: Retained<UNNotificationRequest>) {
        let back = Arc::new(MainThreadBound::new(
            (browser.retain(), key, request),
            browser.mtm(),
        ));
        let answered = RcBlock::new(move |yes: Bool, _: *mut NSError| {
            let back = Arc::clone(&back);
            DispatchQueue::main().exec_async(move || {
                let mtm = MainThreadMarker::new().expect("the main queue");
                let (browser, key, request) = back.get(mtm);
                browser.notice_was_allowed(key, request, yes.as_bool());
            });
        });
        self.center
            .requestAuthorizationWithOptions_completionHandler(
                UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
                &answered,
            );
    }

    /// The buttons of a notice are in a category, and macOS takes all the categories at once.
    fn set_buttons(&self, all: &[(String, Vec<String>)]) {
        let categories = all.iter().map(|(key, buttons)| {
            let buttons = buttons.iter().enumerate().map(|(index, title)| {
                UNNotificationAction::actionWithIdentifier_title_options(
                    &NSString::from_str(&index.to_string()),
                    &NSString::from_str(title),
                    // What a button does is often a tab.
                    UNNotificationActionOptions::Foreground,
                )
            });
            UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
                &NSString::from_str(key),
                &buttons.collect::<Retained<NSArray<_>>>(),
                &NSArray::new(),
                // Without it nobody says that a person closed the notice.
                UNNotificationCategoryOptions::CustomDismissAction,
            )
        });
        let categories: Vec<_> = categories.collect();
        self.center
            .setNotificationCategories(&NSSet::from_retained_slice(&categories));
    }
}

impl Notice {
    /// `is_new` is false for a change, which does not call for attention again.
    fn request(&self, key: &str, folder: &Path, is_new: bool) -> Retained<UNNotificationRequest> {
        let key = NSString::from_str(key);
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&self.title));
        content.setSubtitle(&NSString::from_str(&self.from));
        content.setBody(&NSString::from_str(&self.body));
        content.setCategoryIdentifier(&key);
        if !is_new {
            content.setInterruptionLevel(UNNotificationInterruptionLevel::Passive);
        } else if !self.is_silent {
            content.setSound(Some(&UNNotificationSound::defaultSound()));
        }
        if let Some(picture) = self
            .icon
            .as_ref()
            .and_then(|icon| picture(&folder.join(icon)))
        {
            content.setAttachments(&NSArray::from_retained_slice(&[picture]));
        }
        UNNotificationRequest::requestWithIdentifier_content_trigger(&key, &content, None)
    }
}

/// macOS moves the file away, so it gets a copy.
fn picture(file: &Path) -> Option<Retained<UNNotificationAttachment>> {
    let name = format!(
        "bruma-{}.{}",
        NSUUID::new().UUIDString(),
        file.extension()?.to_str()?
    );
    let copy: PathBuf = std::env::temp_dir().join(name);
    fs::copy(file, &copy).ok()?;
    let url = NSURL::from_file_path(&copy)?;
    // SAFETY: there are no options.
    let picture = unsafe {
        UNNotificationAttachment::attachmentWithIdentifier_URL_options_error(
            ns_string!(""),
            &url,
            None,
        )
    };
    if picture.is_err() {
        // It cannot show some kinds, like SVG.
        let _ = fs::remove_file(copy);
    }
    picture.ok()
}

define_class!(
    /// Hears from macOS, which can call it in any thread.
    // SAFETY: NSObject has no subclassing requirements, and `Listener` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[ivars = Arc<MainThreadBound<Retained<Browser>>>]
    struct Listener;

    unsafe impl NSObjectProtocol for Listener {}

    unsafe impl UNUserNotificationCenterDelegate for Listener {
        /// Without it macOS shows nothing while the person uses Bruma.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_show(&self, _center: &UNUserNotificationCenter, _notice: &UNNotification, done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
            done.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn was_pressed(&self, _center: &UNUserNotificationCenter, response: &UNNotificationResponse, done: &DynBlock<dyn Fn()>) {
            let key = response.notification().request().identifier().to_string();
            let action = response.actionIdentifier();
            // SAFETY: the names are the ones of macOS.
            let press = unsafe {
                if *action == *UNNotificationDismissActionIdentifier {
                    Press::Close
                } else {
                    action.to_string().parse().map_or(Press::Notice, Press::Button)
                }
            };
            let browser = Arc::clone(self.ivars());
            DispatchQueue::main().exec_async(move || {
                let mtm = MainThreadMarker::new().expect("the main queue");
                browser.get(mtm).press_notice(&key, press);
            });
            done.call(());
        }
    }
);

impl Browser {
    fn notices(&self) -> Option<&Notices> {
        Some(self.installed_extensions()?.notices())
    }

    /// Shows a new notice, or another one in the place of the one with that name.
    pub fn notify(&self, extension: &Id, id: String, options: &Options) -> Answer {
        if id.chars().count() > MOST_NAME {
            return Err("The notification's ID should be 500 characters or less.".into());
        }
        if let Some(notices) = self.notices() {
            notices.put(extension, &id, useful(options));
            if let Some(oldest) = notices.one_too_many(extension) {
                self.end_notice(extension, &oldest, false);
            }
            self.show_notice(notices, extension, &id, true);
        }
        Ok(Value::Null)
    }

    /// Returns whether there was one to change.
    pub fn change_notice(&self, extension: &Id, id: &str, changes: &Options) -> bool {
        let Some(notices) = self.notices() else {
            return false;
        };
        let Some(mut options) = notices.options(extension, id) else {
            return false;
        };
        options.extend(useful(changes));
        notices.put(extension, id, options);
        self.show_notice(notices, extension, id, false);
        true
    }

    fn show_notice(&self, notices: &Notices, extension: &Id, id: &str, is_new: bool) {
        notices.asked.set(true);
        let Some(system) = notices.system(self) else {
            return;
        };
        let Some((notice, folder)) = self.read_notice(notices, extension, id) else {
            return;
        };
        let open = notices.open.borrow();
        let open: Vec<_> = open
            .iter()
            .map(|one| (one.extension.clone(), one.id.clone()))
            .collect();
        let buttons = open.iter().filter_map(|(extension, id)| {
            let (notice, _) = self.read_notice(notices, extension, id)?;
            Some((key(extension, id), notice.buttons))
        });
        system.set_buttons(&buttons.collect::<Vec<_>>());
        let key = key(extension, id);
        let request = notice.request(&key, &folder, is_new);
        system.show(self, key, request);
    }

    /// With the folder of its package.
    fn read_notice(
        &self,
        notices: &Notices,
        extension: &Id,
        id: &str,
    ) -> Option<(Notice, PathBuf)> {
        let (package, folder) = self.installed_extensions()?.package(extension)?;
        let options = notices.options(extension, id)?;
        Some((Notice::new(&options, &package), folder))
    }

    fn notice_was_allowed(&self, key: &str, request: &UNNotificationRequest, yes: bool) {
        let (Some(notices), Some((extension, id))) = (self.notices(), from_key(key)) else {
            return;
        };
        if yes
            && notices.has(&extension, id)
            && let Some(system) = notices.system(self)
        {
            return system
                .center
                .addNotificationRequest_withCompletionHandler(request, None);
        }
        if !yes {
            self.end_notice(&extension, id, false);
        }
        // macOS only takes the copy of a picture with a notification that it shows.
        for picture in request.content().attachments() {
            let copy = picture.URL().path().map(|path| path.to_string());
            let _ = copy.map(fs::remove_file);
        }
    }

    /// Returns whether it was open.
    pub fn end_notice(&self, extension: &Id, id: &str, by_person: bool) -> bool {
        let Some(notices) = self.notices() else {
            return false;
        };
        let was_open = notices.take(extension, id);
        if was_open {
            notices.remove(&[key(extension, id)]);
            self.tell_notice(notices, extension, &[("onClosed", json!([id, by_person]))]);
        }
        was_open
    }

    /// For macOS a notice goes away with any press.
    pub fn press_notice(&self, key: &str, press: Press) {
        let (Some(notices), Some((extension, id))) = (self.notices(), from_key(key)) else {
            return;
        };
        // One of another run means nothing to its extension.
        if !notices.take(&extension, id) {
            return;
        }
        notices.remove(&[key.into()]);
        let closed = ("onClosed", json!([id, true]));
        match press {
            Press::Notice => {
                self.window().makeKeyAndOrderFront(None);
                self.tell_notice(notices, &extension, &[("onClicked", json!([id])), closed]);
            }
            Press::Button(index) => {
                let pressed = ("onButtonClicked", json!([id, index]));
                self.tell_notice(notices, &extension, &[pressed, closed]);
            }
            Press::Close => self.tell_notice(notices, &extension, &[closed]),
        }
    }

    /// The background of the extension may be resting, and it takes the events when it starts. One that runs has to
    /// hear about them.
    fn tell_notice(&self, notices: &Notices, extension: &Id, events: &[(&'static str, Value)]) {
        for (name, given) in events {
            notices.add_event(extension, name, given.clone());
        }
        let (this, id) = (self.retain(), extension.clone());
        self.start_background(extension, move || {
            let events = this.notices().map(|notices| notices.events_of(&id));
            let events = events.unwrap_or_default();
            if !events.is_empty() {
                let news = Value::from(events);
                let code = format!("new BroadcastChannel('bruma.events').postMessage({news})");
                this.run_in_extension(&id, code);
            }
        });
    }

    pub fn take_notice_events(&self, extension: &Id) -> Value {
        let Some(notices) = self.notices() else {
            return json!([]);
        };
        let events = notices.events_of(extension);
        notices
            .events
            .borrow_mut()
            .retain(|event| event.extension != *extension);
        events.into()
    }

    /// As Chrome gives them: the names, each with `true`.
    pub fn notices_of(&self, extension: &Id) -> Value {
        let open = self.notices().map(|notices| notices.open.borrow());
        let open = open.iter().flat_map(|open| open.iter());
        let own = open.filter(|one| one.extension == *extension);
        own.map(|one| (one.id.clone(), Value::Bool(true))).collect()
    }

    /// Nobody is asked here. Until the person says no, an extension can try.
    pub fn may_notify(&self, answer: impl Fn(bool) + 'static) {
        let Some(system) = self.notices().and_then(|notices| notices.system(self)) else {
            return answer(true);
        };
        let answer = Arc::new(MainThreadBound::new(answer, self.mtm()));
        let found = RcBlock::new(move |settings: std::ptr::NonNull<UNNotificationSettings>| {
            // SAFETY: macOS passes valid settings.
            let status = unsafe { settings.as_ref() }.authorizationStatus();
            let answer = Arc::clone(&answer);
            DispatchQueue::main().exec_async(move || {
                let mtm = MainThreadMarker::new().expect("the main queue");
                answer.get(mtm)(status != UNAuthorizationStatus::Denied);
            });
        });
        system
            .center
            .getNotificationSettingsWithCompletionHandler(&found);
    }

    pub fn forget_notices(&self, extension: &Id) {
        if let Some(notices) = self.notices() {
            notices.forget(extension);
        }
    }

    /// For the automation: what a person would see, and whether macOS had to ask for permission.
    pub fn shown_notices(&self) -> Value {
        let Some(notices) = self.notices() else {
            return Value::Null;
        };
        let open = notices.open.borrow();
        let open = open.iter().filter_map(|one| {
            let (notice, _) = self.read_notice(notices, &one.extension, &one.id)?;
            Some(json!({
                "key": key(&one.extension, &one.id),
                "title": notice.title,
                "from": notice.from,
                "body": notice.body,
                "buttons": notice.buttons,
                "icon": notice.icon,
                "silent": notice.is_silent,
            }))
        });
        json!({ "asked": notices.asked.get(), "open": open.collect::<Value>() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package() -> Package {
        Package {
            is_signed: false,
            id: Id::parse(&"a".repeat(32)).unwrap(),
            name: "Control".into(),
            version: "1".into(),
            permissions: Vec::new(),
            sites: Vec::new(),
            icon: Some("own.png".into()),
            offered: Vec::new(),
        }
    }

    fn read(options: Value) -> Notice {
        Notice::new(options.as_object().unwrap(), &package())
    }

    #[test]
    fn says_what_the_extension_says_and_who_says_it() {
        let notice = read(json!({
            "type": "list", "title": " Hay 2 ", "message": "Nuevos", "contextMessage": "hoy",
            "items": [{ "title": "uno", "message": "1" }, { "title": "dos" }], "progress": 40,
            "buttons": [{ "title": "Abrir" }, { "title": "No" }, { "title": "tercero" }],
            "silent": true, "iconUrl": format!("webkit-extension://{}/img/a.png?1", "a".repeat(32)),
        }));
        let expected = Notice {
            title: "Hay 2".into(),
            from: "Control".into(),
            body: "Nuevos\nuno 1\ndos \nhoy\n40 %".into(),
            buttons: vec!["Abrir".into(), "No".into()],
            icon: Some("img/a.png".into()),
            is_silent: true,
        };
        assert_eq!(notice, expected);
    }

    #[test]
    fn without_a_title_the_title_is_the_extension() {
        let notice = read(json!({ "title": 3, "buttons": "x", "items": {}, "progress": -1 }));
        assert_eq!(
            (&*notice.title, &*notice.from, &*notice.body),
            ("Control", "", "")
        );
        assert!(notice.buttons.is_empty() && !notice.is_silent);
    }

    #[test]
    fn a_picture_comes_from_its_own_package() {
        for url in [
            format!("webkit-extension://{}/x.png", "b".repeat(32)),
            format!("webkit-extension://{}/../x.png", "a".repeat(32)),
            "https://a.com/x.png".into(),
            "/etc/x.png".into(),
        ] {
            assert_eq!(
                read(json!({ "iconUrl": url })).icon.unwrap(),
                "own.png",
                "{url}"
            );
        }
    }

    #[test]
    fn an_extension_cannot_say_more_than_somebody_reads() {
        let long = "ñ".repeat(MOST_TEXT + 1);
        let many = vec![json!({ "title": long, "more": long }); 50];
        let sent = json!({ "title": long, "imageUrl": long, "items": many, "buttons": many, "silent": true });
        let kept = useful(sent.as_object().unwrap());
        let text = |value: &Value| value.as_str().unwrap().chars().count();
        assert_eq!(text(&kept["title"]), MOST_TEXT);
        assert_eq!(kept["items"].as_array().unwrap().len(), MOST_ITEMS);
        assert_eq!(kept["buttons"].as_array().unwrap().len(), MOST_BUTTONS);
        assert_eq!(text(&kept["items"][0]["title"]), MOST_TEXT);
        assert!(kept.get("imageUrl").is_none() && kept["items"][0].get("more").is_none());
        assert_eq!(kept["silent"], true);
    }

    #[test]
    fn the_oldest_ones_go_when_there_are_too_many() {
        let (notices, id) = (Notices::new(true), package().id);
        for n in 0..=MOST_OPEN {
            assert_eq!(notices.one_too_many(&id), None);
            notices.put(&id, &n.to_string(), Options::new());
        }
        assert_eq!(notices.one_too_many(&id).as_deref(), Some("0"));
        for n in 0..MOST_EVENTS + 5 {
            notices.add_event(&id, "onClosed", n.into());
        }
        let events = notices.events_of(&id);
        assert_eq!(events.len(), MOST_EVENTS);
        assert_eq!(events[0]["given"], 5);
    }

    #[test]
    fn a_name_can_have_anything() {
        let id = package().id;
        let name = key(&id, "a/b https://c");
        assert_eq!(from_key(&name), Some((id, "a/b https://c")));
        assert_eq!(from_key("x/y"), None);
    }
}
