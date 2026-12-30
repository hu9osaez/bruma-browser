mod background;
mod location;
pub mod page;
mod picture;
pub mod search_field;
mod tile;
mod weather;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Weak;

use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::WKWebView;

use bruma_core::address::Address;
use bruma_core::address::inner::Inner;
use bruma_core::history::{self, History, Used, site};
use bruma_core::lasting::Lasting;
use bruma_core::newtab::background::Background;
use bruma_core::newtab::tiles::Fixed;
use bruma_core::newtab::weather::Weather;
use bruma_core::newtab::{Kept, weather as forecast};
use bruma_core::settings::City;

use crate::ask::Asked;
use crate::browser::Browser;
use crate::browser::command::Command;
use crate::page::dialogs::{Question, choose_file};
use crate::ui::dates::has_twelve_hours;
use crate::ui::spoken::Spoken;

/// What `Browser` keeps for the new tabs. Everything starts with the first one.
pub struct Start {
    folder: Option<PathBuf>,
    kept: OnceCell<Kept>,
    /// The sites that the person uses the most, as they were the last time that somebody looked.
    used: RefCell<Vec<Used>>,
    /// Whether nobody looked since the last visit.
    is_old: Cell<bool>,
    is_looking: Cell<bool>,
    /// The icons of the sites that nobody visits any more, once in each run.
    has_cleaned_icons: Cell<bool>,
    /// The number of the last look, which goes up when what it finds is of no use any more.
    look: Cell<u32>,
    /// How wide the icons are that were kept in this run.
    icons: RefCell<HashMap<String, usize>>,
    icon_before_visit: RefCell<Option<SiteIcon>>,
    /// The last answer and its time.
    weather: Cell<Option<(i64, Weather)>>,
    asked_at: Cell<i64>,
    asked: RefCell<Option<Asked>>,
    view: Spoken<Retained<page::NewTabView>>,
    /// Only while some tab shows it.
    picture: RefCell<Weak<picture::Picture>>,
    has_twelve_hours: OnceCell<bool>,
    /// What a test has in the place of where this Mac is.
    place: Option<location::Place>,
}

pub struct SiteIcon {
    pub site: Lasting<String>,
    /// In pixels.
    pub width: usize,
    pub picture: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Puts a tile in the place of the one with the address `old`, or at the end.
    Fix {
        old: Option<String>,
        address: String,
        name: String,
    },
    Release {
        address: String,
    },
    Remove {
        address: String,
    },
    /// Asks for its address and its name. `None` is a new one.
    Edit(Option<String>),
    /// Offers again the sites that were taken away.
    Restore,
    Paint(Background),
    ChoosePicture,
    KeepPicture(PathBuf),
}

/// `None` for the name of no action, or without what it needs.
pub fn parse(name: &str, argument: &str) -> Option<Action> {
    let (first, rest) = argument.split_once(' ').unwrap_or((argument, ""));
    let address = || (!first.is_empty()).then(|| first.to_owned());
    Some(match name {
        "fix-tile" => Action::Fix {
            old: None,
            address: address()?,
            name: rest.into(),
        },
        "release-tile" => Action::Release {
            address: address()?,
        },
        "remove-tile" => Action::Remove {
            address: address()?,
        },
        "edit-tile" => Action::Edit(address()),
        "restore-tiles" => Action::Restore,
        "paint-new-tab" => Action::Paint(Background::named(argument)?),
        "keep-picture" if !argument.is_empty() => Action::KeepPicture(argument.into()),
        _ => return None,
    })
}

impl Start {
    /// `place` is where a test says that this Mac is.
    pub fn new(profile: Option<&Path>, place: Option<(f64, f64)>) -> Self {
        Self {
            folder: profile.map(Path::to_path_buf),
            kept: OnceCell::new(),
            used: RefCell::default(),
            is_old: Cell::new(true),
            is_looking: Cell::default(),
            has_cleaned_icons: Cell::default(),
            look: Cell::default(),
            icons: RefCell::default(),
            icon_before_visit: RefCell::default(),
            weather: Cell::default(),
            asked_at: Cell::new(i64::MIN),
            asked: RefCell::default(),
            view: Spoken::default(),
            picture: RefCell::default(),
            has_twelve_hours: OnceCell::new(),
            place: place.map(|(latitude, longitude)| location::Place {
                latitude,
                longitude,
            }),
        }
    }

    fn kept(&self) -> &Kept {
        self.kept.get_or_init(|| Kept::read(self.folder.as_deref()))
    }

    pub fn save_blocked(&self) {
        if let Some(kept) = self.kept.get() {
            kept.save_blocked();
        }
    }

    fn has_twelve_hours(&self) -> bool {
        *self.has_twelve_hours.get_or_init(has_twelve_hours)
    }
}

impl Browser {
    /// The rules of Bruma stopped a request of `page`. What a private tab does is not counted.
    pub fn count_blocked(&self, page: &WKWebView) {
        if let Some(one) = self.privacy_of_tab(page).and_then(|own| own.lasting(1)) {
            self.start().kept().count_blocked(one);
        }
    }

    fn has_hidden_sites(&self) -> bool {
        !self.start().kept().now().hidden.is_empty()
    }

    fn has_room_for_sites(&self) -> bool {
        self.start().kept().now().has_room()
    }

    pub fn needs_icon(&self, site: &str, width: usize) -> bool {
        let icons = self.start().icons.borrow();
        icons.get(site).is_none_or(|kept| *kept < width)
    }

    /// `picture` was made by Bruma, whatever the site sent.
    pub fn keep_icon(&self, icon: SiteIcon) {
        let start = self.start();
        if !self
            .visits()
            .history
            .keep_icon_if_visited(&icon.site, &icon.picture)
        {
            start.icon_before_visit.replace(Some(icon));
            return;
        }
        let bar = self.bookmarks().bar.borrow().clone();
        if let Some(bar) = bar {
            bar.icon_changed(&icon.site);
        }
        let mut icons = start.icons.borrow_mut();
        icons.insert(icon.site.into_inner(), icon.width);
        drop(icons);
        self.inner_changed(Inner::NewTab);
    }

    pub fn visit_counted(&self) {
        let start = self.start();
        start.is_old.set(true);
        if let Some(icon) = start.icon_before_visit.take() {
            self.keep_icon(icon);
        }
    }

    /// The new tabs do not wait for this, which reads the whole history. They show the last answer until it is done.
    fn look_for_sites(&self) {
        let start = self.start();
        if !start.is_old.get() || start.is_looking.replace(true) {
            return;
        }
        // A visit from here on may not be in the answer.
        start.is_old.set(false);
        let (look, most) = (start.look.get(), start.kept().now().needs());
        let back = MainThreadBound::new(self.retain(), self.mtm());
        let history = &self.visits().history;
        history.look_for_most_used(most, history::now(), move |used| {
            DispatchQueue::main().exec_async(move || {
                let this = back.into_inner(MainThreadMarker::new().expect("the main queue"));
                if this.start().look.get() == look {
                    this.sites_found(most, used);
                }
            });
        });
    }

    fn sites_found(&self, most: usize, used: Option<Vec<Used>>) {
        let start = self.start();
        start.is_looking.set(false);
        let history = &self.visits().history;
        let used = used.unwrap_or_else(|| history.most_used(most, history::now()));
        if start.used.replace(used.clone()) != used {
            self.inner_changed(Inner::NewTab);
        }
        if !start.has_cleaned_icons.replace(true) {
            let kept = self.sites_with_a_place();
            history.forget_icons(|site| kept.contains(site));
        }
    }

    /// The same, when the last answer is wrong and so is the one that may be on its way.
    fn look_again_for_sites(&self) {
        let start = self.start();
        start.look.set(start.look.get().wrapping_add(1));
        start.is_looking.set(false);
        start.is_old.set(true);
        self.look_for_sites();
    }

    /// The sites of the bookmarks and of the tiles that the person fixed.
    fn sites_with_a_place(&self) -> HashSet<String> {
        let (now, marks) = (self.start().kept().now(), self.bookmarks().kept.now());
        let fixed = now.fixed.iter().map(|fixed| site(&fixed.address));
        marks
            .sites()
            .into_iter()
            .chain(fixed)
            .map(String::from)
            .collect()
    }

    /// Deletes a part of the history, and with it what the new tab knew. A tile that the person fixed and a bookmark are not
    /// visits, so they keep their icons.
    pub fn forget_visits(&self, forget: impl FnOnce(&History) -> bool) -> bool {
        let start = self.start();
        let history = &self.visits().history;
        let sites = self.sites_with_a_place().into_iter();
        let icons: Vec<_> = sites
            .filter_map(|site| Some((history.icon(&site)?, site)))
            .collect();
        let is_deleted = forget(history);
        for (icon, site) in icons {
            history.put_icon(&site, &icon);
        }
        start.icons.take();
        start.icon_before_visit.take();
        start.used.take();
        self.inner_changed(Inner::NewTab);
        self.look_again_for_sites();
        is_deleted
    }

    /// Asks for the weather of the city of the person when what there is is old. Nothing leaves without a city.
    fn ask_weather(&self) {
        let Some(city) = self.settings().now().city.clone() else {
            return;
        };
        let (start, now) = (self.start(), history::now());
        let is_fresh = start
            .weather
            .get()
            .is_some_and(|(at, _)| now - at < forecast::FRESH);
        if is_fresh || now.saturating_sub(start.asked_at.get()) < forecast::RETRY {
            return;
        }
        start.asked_at.set(now);
        let this = self.retain();
        let asked = self.asker().get(&forecast::address(&city), move |answer| {
            let weather = answer.and_then(|answer| forecast::read(&answer));
            if let Some(weather) = weather {
                this.start().weather.set(Some((history::now(), weather)));
            }
            this.inner_changed(Inner::NewTab);
        });
        start.asked.replace(Some(asked));
    }

    fn change_city(&self, city: Option<City>) {
        self.settings().change(|now| now.city = city);
        let start = self.start();
        start.asked.take();
        start.weather.set(None);
        start.asked_at.set(i64::MIN);
        self.ask_weather();
        self.inner_changed(Inner::NewTab);
    }

    pub fn act_on_start(&self, action: Action) -> Result<(), &'static str> {
        let kept = self.start().kept();
        match action {
            Action::Fix { old, address, name } => {
                let Some(Address::Web(address)) = Address::from_typed(&address) else {
                    return Err("not an address");
                };
                let new = Fixed::new(&address, &name);
                if !kept.change(|now| now.fix(old.as_deref(), new)) {
                    return Err("there is no room");
                }
                self.start().is_old.set(true);
                self.look_for_sites();
            }
            Action::Release { address } => {
                if !kept.change(|now| now.release(&address)) {
                    return Err("no such tile");
                }
            }
            Action::Remove { address } => {
                kept.change(|now| now.remove(&address));
                // One more site can take its place.
                self.look_again_for_sites();
            }
            Action::Restore => kept.change(|now| now.hidden.clear()),
            Action::Edit(address) => {
                let name = address
                    .as_deref()
                    .and_then(|address| self.name_of_tile(address));
                let typed = address.clone().unwrap_or_default();
                self.ask_for_tile(address, &typed, &name.unwrap_or_default(), "");
            }
            Action::Paint(Background::Picture) => return Err("it needs a file"),
            Action::Paint(background) => {
                kept.change(|now| now.background = background);
                self.forget_picture();
            }
            Action::ChoosePicture => self.choose_picture(),
            Action::KeepPicture(file) => self.keep_picture(&file)?,
        }
        self.inner_changed(Inner::NewTab);
        Ok(())
    }

    fn name_of_tile(&self, address: &str) -> Option<String> {
        let start = self.start();
        let tiles = start.kept().now().tiles(&start.used.borrow());
        let tile = tiles.into_iter().find(|tile| tile.address == address);
        tile.map(|tile| tile.name)
    }

    /// `old` is the tile that changes. `detail` says why it asks again.
    fn ask_for_tile(&self, old: Option<String>, address: &str, name: &str, detail: &str) {
        let mtm = self.mtm();
        let field = |text: &str, hint: &str| {
            let field = NSTextField::textFieldWithString(&NSString::from_str(text), mtm);
            field.setPlaceholderString(Some(&NSString::from_str(hint)));
            field.setAccessibilityLabel(Some(&NSString::from_str(hint)));
            field
        };
        let address = field(address, &t!("start.address"));
        let name = field(name, &t!("start.name"));
        let fields = NSStackView::new(mtm);
        fields.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        for field in [&address, &name] {
            field
                .widthAnchor()
                .constraintEqualToConstant(260.0)
                .setActive(true);
            fields.addArrangedSubview(field);
        }
        fields.setFrameSize(fields.fittingSize());
        // SAFETY: both live in the same window.
        unsafe { address.setNextKeyView(Some(&name)) };
        let title = if old.is_some() {
            t!("start.edit_site")
        } else {
            t!("start.add_site")
        };
        let alert = self.new_alert(&Question {
            title: title.into(),
            detail: &NSString::from_str(detail),
            accept: &t!("start.save"),
            can_refuse: true,
            field: None,
        });
        alert.setAccessoryView(Some(&fields));
        alert.window().setInitialFirstResponder(Some(&address));
        let this = self.retain();
        self.show_alert(&alert, move |button| {
            if button != Some(0) {
                return;
            }
            let (address, name) = (address.stringValue(), name.stringValue());
            let (address, name) = (address.to_string(), name.to_string());
            if let Some(Address::Web(_)) = Address::from_typed(&address) {
                let old = old.clone();
                this.run_from_window(Command::Start(Action::Fix { old, address, name }));
            } else {
                let detail = t!("start.needs_address");
                this.ask_for_tile(old.clone(), &address, &name, &detail);
            }
        });
    }

    fn choose_picture(&self) {
        let panel = NSOpenPanel::openPanel(self.mtm());
        picture::only_pictures(&panel);
        panel.setMessage(Some(&say!("start.choose_picture_for")));
        panel.setPrompt(Some(&say!("start.choose")));
        let this = self.retain();
        choose_file(&panel, self.window(), move |file| {
            this.run_from_window(Command::Start(Action::KeepPicture(file)));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_what_the_tests_ask_for() {
        let address = || "https://a.test/".to_owned();
        for (name, argument, action) in [
            (
                "fix-tile",
                "https://a.test/ My site",
                Action::Fix {
                    old: None,
                    address: address(),
                    name: "My site".into(),
                },
            ),
            (
                "remove-tile",
                "https://a.test/",
                Action::Remove { address: address() },
            ),
            ("edit-tile", "", Action::Edit(None)),
            ("paint-new-tab", "dusk", Action::Paint(Background::Dusk)),
            (
                "keep-picture",
                "/a b.png",
                Action::KeepPicture("/a b.png".into()),
            ),
        ] {
            assert_eq!(parse(name, argument), Some(action));
        }
        for (name, argument) in [("fix-tile", ""), ("paint-new-tab", "red"), ("fly", "")] {
            assert_eq!(parse(name, argument), None);
        }
    }
}
