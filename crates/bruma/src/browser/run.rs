//! What each command does, and whether it can be done now.

use objc2::DefinedClass;
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::address::Address;
use bruma_core::address::inner::Inner;
use bruma_core::article::Change;
use bruma_core::lasting::Privacy;
use bruma_core::settings::Settings;
use bruma_core::sites::Rule;
use bruma_core::sites::zooms::step;
use bruma_core::tabs::{Placement, Tabs};

use super::{Browser, IS_ASLEEP, NO_GROUP, NO_TAB, SHIELD};
use crate::browser::command::Command;
use crate::page::find::Step;
use crate::page::inspector;
use crate::page::tab::{Page, Tab, url_on_screen};
use crate::sites::blocker::Status;

impl Browser {
    pub fn blocking(&self, page: &WKWebView) -> Status {
        self.blocking_at(self.url_of(page).as_deref(), self.privacy_of(page))
    }

    /// What the lists do with `url` in the tabs of that kind.
    pub fn blocking_at(&self, url: Option<&NSURL>, privacy: Privacy) -> Status {
        let blocker = &self.ivars().blocker;
        self.with_sites(privacy, |sites| blocker.status(url, sites))
    }

    /// Makes `page` block what it has to while it shows `url`.
    pub(super) fn block(&self, page: &WKWebView, url: Option<&NSURL>) {
        let status = self.blocking_at(url, self.privacy_of(page));
        self.awake(page, |awake| awake.blocks = Some(status));
        self.ivars().blocker.apply(page, status);
    }

    /// `page` asks to go to `url`, and may never get there. Until something comes from there it blocks what it did, or it
    /// could show its ads with a visit to a site that may.
    pub(super) fn block_on_the_way(&self, page: &WKWebView, url: &NSURL) {
        let has_document = self.awake(page, |awake| awake.document.is_some());
        let status = self.blocking_at(Some(url), self.privacy_of(page));
        if has_document != Some(true) || status != Status::Off {
            self.block(page, Some(url));
        }
    }

    /// The same as `block`, without telling WebKit what it knows.
    pub(super) fn block_there(&self, page: &WKWebView, url: Option<&NSURL>) {
        let status = self.blocking_at(url, self.privacy_of(page));
        if self.awake(page, |awake| awake.blocks) != Some(Some(status)) {
            self.block(page, url);
        }
    }

    /// `page` did not get where it asked to go. It blocks again what its own site has to, and not what the other one does,
    /// unless it already asked for another place.
    pub(super) fn stays_where_it_was(&self, page: &WKWebView) {
        let goes_on = self.awake(page, |awake| {
            awake.leaving = awake.leaving.saturating_sub(1);
            awake.leaving > 0
        });
        if goes_on == Some(false)
            && let Some(url) = url_on_screen(page)
        {
            self.block_there(page, Some(&url));
        }
    }

    /// Pages keep what they already loaded. The ones asleep get their rules when they load again.
    pub(super) fn blocking_changed(&self) {
        for page in self.tabs().0.iter().filter_map(Tab::page) {
            self.block(page, unsafe { page.URL() }.as_deref());
        }
        self.sync();
    }

    /// Makes `page` load the next time with the rules of the site that it shows.
    pub fn treat(&self, page: &WKWebView) {
        self.treat_as(page, unsafe { page.URL() }.as_deref());
    }

    /// `page` can be the view of an article too.
    pub fn treat_as(&self, page: &WKWebView, url: Option<&NSURL>) {
        self.block(page, url);
    }

    pub fn run_from_window(&self, command: Command) {
        // An error is a tab that is not there or an address nobody can load. A person sees that nothing happened.
        if self.run(command).is_err() {
            NSBeep();
        }
    }

    pub fn can_run(&self, command: &Command) -> bool {
        let front = self.front();
        // With a tab that sleeps there is an address, and nothing to do with its page.
        let page = front.page();
        match command {
            Command::Back => page.is_some_and(|page| self.can_go_back(page)),
            Command::Forward => page.is_some_and(|page| self.can_go_forward(page)),
            Command::ToggleReader => self.has_article() || self.is_reading(),
            Command::ShowReaderLook => self.is_reading(),
            Command::Reload
            | Command::ReloadWithoutCache
            | Command::CopyAddress
            | Command::Share => front.has_web(),
            Command::ToggleFloating => {
                page.is_some() && front.has_web() || self.floating_tab().is_some()
            }
            Command::PasteAndGo => self.has_copied_text(),
            Command::DuplicateTab(None) => self.can_duplicate(),
            Command::Stop => front.is_loading(),
            Command::Find if self.front_inner().is_some() => true,
            Command::Find
            | Command::FindNext
            | Command::FindPrevious
            | Command::Print
            | Command::StopSound(None)
            | Command::ToggleInspector => page.is_some() && front.has_web(),
            Command::ZoomIn | Command::ZoomOut | Command::ActualSize => page.is_some(),
            Command::ReopenTab => self.can_reopen(),
            Command::SavePage | Command::ExportPdf => self.can_save_page(),
            Command::Bookmarks(action) => self.can_act_on_bookmarks(action),
            Command::ToggleRule(rule) => {
                let waits = *rule == Rule::ShowsAds
                    && self.blocking_at(front.address().as_deref(), front.privacy)
                        == Status::Preparing;
                !waits && front.site().is_ok()
            }
            _ => true,
        }
    }

    fn can_go_back(&self, page: &Page) -> bool {
        (unsafe { page.canGoBack() })
            || self.can_step_in_article(page, true)
            || self.can_return_to_inner(page)
            || self.can_go_before_inner(page)
    }

    fn can_go_forward(&self, page: &Page) -> bool {
        (unsafe { page.canGoForward() })
            || self.can_step_in_article(page, false)
            || self.can_go_on_from_inner(page)
    }

    fn go_back(&self, page: &Page) {
        if !self.step_in_article(true) && !self.return_to_inner(page) && !self.go_before_inner(page)
        {
            self.go(page, unsafe { page.goBack() }, None);
        }
    }

    fn go_forward(&self, page: &Page) {
        if !self.step_in_article(false) && !self.go_on_from_inner(page) {
            self.go(page, unsafe { page.goForward() }, None);
        }
    }

    /// A tab that sleeps loads its page when it wakes up, so it only does that.
    fn reload(&self, load: impl FnOnce(&Page)) {
        match self.front_page() {
            Some(page) => load(&page),
            None => drop(self.wake_front()),
        }
    }

    pub fn run(&self, command: Command) -> Result<(), &'static str> {
        self.dismiss_sheet();
        self.close_suggestions();
        if command != Command::SearchTabs {
            self.close_switcher();
        }
        self.person_acted();
        let page = || self.front_page().ok_or(IS_ASLEEP);
        let select = |index| {
            let exists = self.change_tabs(|tabs| tabs.select(index));
            exists.then_some(()).ok_or(NO_TAB)
        };
        let change = |change: &dyn Fn(&mut Tabs<Tab>) -> bool, error| {
            self.change_tabs(change).then_some(()).ok_or(error)
        };
        match command {
            Command::NewTab(None) => drop(self.open_url(None, Placement::Last)),
            Command::NewTab(Some(Address::Inner(inner))) | Command::Go(Address::Inner(inner)) => {
                self.open_inner(inner)
            }
            Command::NewTab(Some(address)) => {
                let request = self.request(&address)?;
                self.load_in_new_page(&request, Placement::Last, Privacy::Normal)
            }
            Command::NewPrivateTab(address) => {
                let request = address.map(|address| self.request(&address)).transpose()?;
                self.open_private(request.as_deref())
            }
            Command::CloseTab(index) => self.close(index)?,
            Command::CloseActiveTab => self.close(self.tabs().1)?,
            Command::DuplicateTab(index) => self.duplicate_tab(index)?,
            Command::StopSound(index) => self.stop_sound(index)?,
            Command::MuteTab(index, silent) => self.mute_tab(index, silent)?,
            Command::MuteSite(privacy, host, silent) => self.mute_site(privacy, &host, silent),
            Command::ReopenTab => self.reopen_tab()?,
            Command::SelectTab(index) => select(index)?,
            Command::SelectLastTab => select(self.tabs().0.len() - 1)?,
            Command::NextTab => self.change_tabs(Tabs::select_next),
            Command::PreviousTab => self.change_tabs(Tabs::select_previous),
            Command::SearchTabs => self.toggle_switcher()?,
            Command::MoveTab(index, to) => change(
                &|tabs| tabs.move_tab(index, to),
                "the tab does not go there",
            )?,
            Command::SetPinned(index, pinned) => {
                change(&|tabs| tabs.set_pinned(index, pinned), NO_TAB)?
            }
            Command::GroupTab(index) => change(&|tabs| tabs.new_group(index).is_some(), NO_TAB)?,
            Command::JoinGroup(index, id) => change(&|tabs| tabs.join(index, id), NO_GROUP)?,
            Command::LeaveGroup(index) => change(&|tabs| tabs.leave(index), NO_GROUP)?,
            Command::NewTabInGroup(id) => {
                change(&|tabs| tabs.group(id).is_some(), NO_GROUP)?;
                self.open_url(None, Placement::Last);
                change(&|tabs| tabs.join(tabs.len() - 1, id), NO_GROUP)?
            }
            Command::MoveGroup(id, before) => {
                let there = "the group does not go there";
                change(&|tabs| tabs.move_group(id, before), there)?
            }
            Command::ToggleGroup(id) => {
                change(&|tabs| tabs.group(id).is_some(), NO_GROUP)?;
                if !self.change_tabs(|tabs| tabs.toggle(id)) {
                    self.open_url(None, Placement::Last);
                    change(&|tabs| tabs.toggle(id), NO_GROUP)?
                }
            }
            Command::NameGroup(id, name) => {
                change(&|tabs| tabs.rename(id, name.clone()), NO_GROUP)?
            }
            Command::PaintGroup(id, color) => change(&|tabs| tabs.paint(id, color), NO_GROUP)?,
            Command::EditGroup(id) => {
                change(&|tabs| tabs.group(id).is_some(), NO_GROUP)?;
                self.ivars().strip.edit_group(id)
            }
            Command::Ungroup(id) => change(&|tabs| tabs.ungroup(id), NO_GROUP)?,
            Command::CloseGroup(id) => self.close_group(id)?,
            Command::Go(address) => {
                let request = self.request(&address)?;
                // Its history comes back first, and the address goes after it.
                let page = self.wake_front();
                let navigation = unsafe { page.loadRequest(&request) };
                self.go(&page, navigation, Some(request));
                self.focus_page();
            }
            Command::EditAddress => self.ivars().address.edit(),
            Command::CopyAddress => self.copy_address()?,
            Command::PasteAndGo => self.paste_and_go()?,
            Command::Share => self.share()?,
            Command::Back => self.go_back(&page()?),
            Command::Forward => self.go_forward(&page()?),
            Command::GoHome => return self.go_home().map(|()| self.sync()),
            Command::SetHome(address) => {
                let is_good = self.change_settings(|now| now.home.go_to(&address));
                is_good.then_some(()).ok_or("not an address")?
            }
            Command::ToggleHomeButton => {
                self.change_settings(|now| now.home.has_button = !now.home.has_button);
                self.place_buttons();
            }
            Command::StartWith(start) => self.change_settings(|now| now.home.start = start),
            Command::SearchWith(engine) => self.change_settings(|now| now.search.engine = engine),
            Command::Speak(language) => self.choose_language(language),
            Command::ToggleSuggestions => {
                self.change_settings(|now| now.search.suggests = !now.search.suggests)
            }
            Command::Reload => self.reload(|page| drop(unsafe { page.reload() })),
            Command::ReloadWithoutCache => {
                self.reload(|page| drop(unsafe { page.reloadFromOrigin() }))
            }
            Command::Stop => {
                let page = page()?;
                unsafe { page.stopLoading() };
                // Nothing says that it ended when it had not begun.
                self.navigation_ended(&page, None);
            }
            Command::ToggleRule(rule) => {
                if !self.can_run(&command) {
                    return Err("no site, or no lists to block with yet");
                }
                let front = self.front();
                self.toggle_rule(front.privacy, &front.site()?, rule);
            }
            Command::ToggleRuleOf(site, rule) => self.toggle_rule(Privacy::Normal, &site, rule),
            Command::ForgetSite(site) => {
                self.forget_site(&site);
                if let Some(window) = self.settings_window() {
                    window.drop_site(&site);
                }
            }
            Command::OpenBlocked(index) => self.open_blocked(index)?,
            Command::AllowWindows => self.allow_windows()?,
            Command::AskToClearData(site) => self.ask_to_clear_data(site),
            Command::ClearData(site) => self.clear_data(site),
            Command::ShowSite => self.site_panel().toggle(&self.ivars().buttons[SHIELD]),
            Command::ShowSettings => self.show_settings(),
            Command::ToggleColumn => self.toggle_column(),
            Command::Print => self.print(&self.view_of(&page()?)),
            Command::ToggleFloating => self.toggle_floating(),
            Command::ToggleReader => self.toggle_reader()?,
            Command::ShowReaderLook => self.ivars().reader_panel.toggle()?,
            Command::ChangeReader(change) => self.change_reader(change),
            Command::ToggleInspector => inspector::toggle(&*page()?)?,
            Command::Find if self.front_inner().is_some_and(|inner| inner.search()) => (),
            Command::Find => self.open_finder()?,
            Command::FindNext => self.find(Step::Next)?,
            Command::FindPrevious => self.find(Step::Previous)?,
            Command::ZoomIn if self.is_reading() => self.change_reader(Change::Larger),
            Command::ZoomOut if self.is_reading() => self.change_reader(Change::Smaller),
            Command::ActualSize if self.is_reading() => self.change_reader(Change::UsualSize),
            Command::ZoomIn => self.step_zoom(&page()?, true),
            Command::ZoomOut => self.step_zoom(&page()?, false),
            Command::ActualSize => self.set_zoom(&*page()?, 1.0),
            Command::ChooseExtension => self.choose_extension(),
            Command::InstallExtension(file) => self.install_extension(file)?,
            Command::ManageExtensions => self.open_inner(Inner::Extensions),
            Command::ShowExtensions => self.toggle_extensions_menu()?,
            Command::PinExtension(id) => self.pin_extension(&id)?,
            Command::ToggleExtension(id) => self.toggle_extension(&id)?,
            Command::InstallShownExtension => self.install_shown_extension()?,
            Command::RemoveExtension(id) => self.ask_to_remove_extension(&id, None, |_| ())?,
            Command::PressExtension(id) => self.press_extension(&id)?,
            Command::ShowExtensionOptions(id) => self.show_extension_options(&id)?,
            Command::ShowHistory => self.open_inner(Inner::History),
            Command::AskToClearHistory => self.ask_to_clear_history(),
            Command::ClearHistory(span) => self.clear_history(span),
            Command::ForgetPages(addresses) => self.forget_pages(&addresses),
            Command::Start(action) => self.act_on_start(action)?,
            Command::SavePage => self.save_page()?,
            Command::ExportPdf => self.export_pdf()?,
            Command::ShowDownloads => {
                self.download_list().close();
                self.open_inner(Inner::Downloads);
            }
            Command::ToggleDownloadList => self.download_list().toggle()?,
            Command::CancelDownload(id) => self.downloads().cancel(id)?,
            Command::ResumeDownload(id) => self.resume_download(id)?,
            Command::OpenDownload(id) => self.open_download(id)?,
            Command::RevealDownload(id) => self.reveal_download(id)?,
            Command::ForgetDownload(id) => self.downloads().forget(id)?,
            Command::ClearDownloads => self.downloads().clear(),
            Command::ShowUsage => self.show_usage(),
            Command::SleepTab(index) => self.ask_to_sleep(index)?,
            Command::SleepAfter(idle) => self.sleep_after(idle),
            Command::Bookmarks(action) => self.act_on_bookmarks(action)?,
        }
        self.sync();
        Ok(())
    }

    /// Changes the settings, and what their window shows.
    fn change_settings<T>(&self, change: impl FnOnce(&mut Settings) -> T) -> T {
        let mut result = None;
        self.settings().change(|now| result = Some(change(now)));
        if let Some(window) = self.settings_window() {
            window.refresh();
        }
        result.expect("the change ran")
    }

    pub(super) fn open_finder(&self) -> Result<(), &'static str> {
        // A page of Bruma has its own search or none: behind it there is only an empty web view.
        if self.front_inner().is_some() || !self.can_run(&Command::Find) {
            return Err("no page to look in");
        }
        let page = self.front_page().ok_or(IS_ASLEEP)?;
        self.finder().open(&self.view_of(&page));
        Ok(())
    }

    fn step_zoom(&self, page: &Page, larger: bool) {
        self.set_zoom(page, step(unsafe { page.pageZoom() }, larger));
    }

    /// With the bar closed it opens, with the text of the last time.
    pub(super) fn find(&self, step: Step) -> Result<(), &'static str> {
        if !self.finder().is_open() {
            self.open_finder()?;
        }
        self.finder().search(step);
        Ok(())
    }
}
