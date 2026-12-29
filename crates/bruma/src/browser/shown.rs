//! Keeps the window like the tab in front: the address, the buttons and the other windows.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::address::inner::Inner;

use super::setup::dress;
use super::{
    BUTTONS, Browser, HOME, PROGRESS_HEIGHT, RELOAD, SHIELD, SHIELD_OFF, SHIELD_PREPARING, STOP,
};
use crate::extensions::Extensions;
use crate::page::tab::{self, Page, Tab};
use crate::settings::SettingsWindow;
use crate::sites::blocker::{self, Status};
use crate::strip::{Shown, Title};
use crate::usage::window::UsageWindow;
use crate::window::bar::BarButton;

impl Browser {
    /// The row with the address, and after it the buttons of the extensions and the downloads.
    pub(super) fn bar_views(&self) -> Vec<Retained<NSView>> {
        let iv = self.ivars();
        let has_home = self.settings().now().home.has_button;
        let mut buttons = iv.buttons.clone();
        if !has_home {
            buttons.remove(HOME);
        }
        let mut views: Vec<_> = buttons.into_iter().map(view).collect();
        views.push(iv.capsule.clone());
        let extensions = self.extension_buttons().into_iter();
        let downloads = iv.download_list.get().and_then(|list| list.button());
        views.extend(extensions.chain(downloads).map(view));
        views
    }

    /// What each button of that row is called, and nothing for the address.
    pub fn bar_labels(&self) -> Vec<Option<String>> {
        let label = |view: &Retained<NSView>| view.accessibilityLabel().map(|it| it.to_string());
        self.bar_views().iter().map(label).collect()
    }

    pub fn place_buttons(&self) {
        self.ivars().bar.show(&self.bar_views());
    }

    /// What goes after the address: the notice of the windows that did not open, and the buttons that only some pages have.
    pub fn place_in_address(&self) {
        let iv = self.ivars();
        let mut buttons: Vec<_> = self.store_button().into_iter().collect();
        buttons.extend(iv.reader_panel.show(self.has_article(), self.is_reading()));
        buttons.extend(iv.zoom_indicator.refresh());
        let buttons = buttons.into_iter().map(view).collect();
        iv.address.show_at_end(self.notice_button(), buttons);
    }

    pub fn address_text(&self) -> String {
        self.ivars().address.stringValue().to_string()
    }

    /// Makes the window show what the pages say. Safe to call at any time.
    pub fn sync(&self) {
        let iv = self.ivars();
        self.end_private();
        self.wake_empty_front();
        self.show_veil(&self.front());
        if let Some(page) = self.front_page() {
            self.follow_article(&page);
            self.show(&page);
        }
        self.ask_held();
        self.show_blocked();
        if let Some(page) = self.front_page() {
            self.show_inner(&page);
        }

        let (tabs, active) = self.tabs();
        let titles: Vec<_> = tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| Title {
                key: Retained::as_ptr(&tab.web) as usize,
                text: tab.label().to_string(),
                asleep: tab.page().is_none(),
                loading: tab.is_loading(),
                asks: index != active && tab.page().is_some_and(|page| self.is_asking(page)),
                private: tab.is_private(),
                mark: tab.mark(),
                sound: self.hush(tab),
                site: tab.host().map(|host| {
                    let is_muted = self.with_muted(tab.privacy, |muted| muted.has(&host));
                    (host, is_muted)
                }),
            })
            .collect();
        iv.window
            .setTitle(&NSString::from_str(&titles[active].text));
        iv.address.set_private(titles[active].private);
        let (groups, own) = self.groups();
        iv.strip.show(Shown {
            tabs: titles,
            own,
            pinned: self.pinned_count(),
            groups,
            active,
        });
        if iv.address.currentEditor().is_none() || iv.address.is_untouched() {
            self.show_address();
        }
        self.show_star();

        let front = self.front();
        let loading = front.is_loading();
        dress(
            &iv.buttons[RELOAD],
            if loading { STOP } else { RELOAD },
            None,
        );
        let url = front.address();
        let site = blocker::site(url.as_deref());
        let (shield, site) = match self.blocking_at(url.as_deref(), front.privacy) {
            Status::Preparing => (SHIELD_PREPARING, None),
            Status::On => (SHIELD, site),
            Status::Off => (SHIELD_OFF, site),
        };
        dress(&iv.buttons[SHIELD], shield, site.as_deref());
        for button in &iv.buttons {
            let (.., command) = &BUTTONS[button.tag() as usize];
            button.setEnabled(self.can_run(command));
        }
        iv.line.setHidden(self.front_inner().is_some());
        iv.progress.setHidden(!loading);
        if let Some(page) = front.page().filter(|_| loading) {
            self.show_progress(page);
        }
        if iv.extensions.as_ref().is_some_and(Extensions::has_any) {
            self.tell_extensions();
        }
        if let Some(panel) = iv.site_panel.get() {
            panel.refresh();
        }
        self.refresh_switcher();
        self.place_in_address();
        self.save_soon();
        self.let_rest();
        self.watch_unused();
    }

    fn show_progress(&self, page: &Page) {
        let mut frame = self.content().bounds();
        frame.origin.y = frame.size.height - PROGRESS_HEIGHT;
        frame.size = NSSize::new(
            frame.size.width * unsafe { page.estimatedProgress() },
            PROGRESS_HEIGHT,
        );
        self.ivars().progress.setFrame(frame);
        self.name_progress(page);
    }

    /// What VoiceOver says of the bar.
    fn name_progress(&self, page: &Page) {
        let bar = &self.ivars().progress;
        let (tabs, active) = self.tabs();
        let label = say!("bar.loading", title = tabs[active].title());
        bar.setAccessibilityLabel(Some(&label));
        let done = unsafe { page.estimatedProgress() } * 100.0;
        let done = NSString::from_str(&format!("{done:.0} %"));
        // SAFETY: the value of a progress indicator can be a text.
        unsafe { bar.setAccessibilityValue(Some(&done)) };
    }

    /// Only the page in front is in the window: the others would keep their graphics memory.
    pub(super) fn show(&self, page: &Page) {
        let content = self.content();
        let view = &self.view_of(page);
        let is_here =
            |page: &Page| unsafe { page.superview() }.is_some_and(|parent| *parent == *content);
        // In full screen WebKit has the page in a window of its own.
        if is_here(view) || unsafe { page.fullscreenState() } != WKFullscreenState::NotInFullscreen
        {
            return;
        }
        self.clear_page_area();
        self.put_in_page_area(view);
        let inner = self.inner_of(page).filter(|inner| *inner != Inner::NewTab);
        if unsafe { page.URL() }.is_some() || inner.is_some() {
            self.focus_page();
        } else {
            self.show_address();
            self.ivars().address.edit();
        }
    }

    /// Takes away the page of another tab, and what was over it.
    pub fn clear_page_area(&self) {
        self.dismiss_sheet();
        self.hide_link();
        self.ivars().zoom_indicator.close();
        if let Some(finder) = self.used_finder() {
            finder.close();
        }
        let content = self.content();
        let is_here =
            |page: &&Page| unsafe { page.superview() }.is_some_and(|parent| *parent == *content);
        for other in self.tabs().0.iter().flat_map(Tab::views).filter(is_here) {
            other.removeFromSuperview();
        }
    }

    /// As big as it, below the line and the progress, and below what covers a page that wakes up.
    pub fn put_in_page_area(&self, view: &NSView) {
        view.setFrame(self.content().bounds());
        let veil = self.front_veil();
        let above: &NSView = match &veil {
            Some(veil) => veil,
            None => &self.ivars().line,
        };
        self.content().addSubview_positioned_relativeTo(
            view,
            NSWindowOrderingMode::Below,
            Some(above),
        );
    }

    pub(super) fn show_address(&self) {
        let (front, address) = (self.front(), &self.ivars().address);
        let url = front.address();
        address.show(&tab::text(url.as_deref()).to_string());
        let awake = front.as_awake();
        let is_refused = awake.is_some_and(|awake| awake.refused.is_some());
        address.set_asleep(awake.is_none());
        address.set_own(awake.is_some_and(|awake| awake.is_own));
        address.warn(!is_refused && self.is_unsafe(url.as_deref(), front.privacy));
    }

    pub fn focus_page(&self) {
        if let Some(veil) = self.front_veil() {
            self.window().makeFirstResponder(Some(&veil));
            return;
        }
        let Some(page) = self.front_page() else {
            return;
        };
        let view = self.view_of(&page);
        let inner = self.front_inner();
        let first = inner.as_ref().and_then(|inner| inner.first());
        self.window().makeFirstResponder(first.or(Some(&view)));
    }

    pub fn page_on_screen(&self) -> NSRect {
        let area = self.content();
        let area = area.convertRect_toView(area.bounds(), None);
        self.window().convertRectToScreen(area)
    }

    pub fn page_size(&self) -> NSSize {
        self.content().bounds().size
    }

    pub fn usage_window(&self) -> &RefCell<Option<Retained<UsageWindow>>> {
        &self.ivars().usage
    }

    /// Any window of Bruma but the one with the tabs, when a person is using it. WebKit has its own for its inspector.
    pub fn other_window_in_use(&self) -> Option<Retained<NSWindow>> {
        let window = NSApplication::sharedApplication(self.mtm()).keyWindow()?;
        let can_close = window.styleMask().contains(NSWindowStyleMask::Closable);
        // In full screen WebKit takes the page to a window that can close too.
        let page = self.front_page();
        let page_window = page.and_then(|page| page.window());
        let has_page = page_window.is_some_and(|own| own == window);
        (can_close && !has_page && *window != *self.window()).then_some(window)
    }

    pub fn settings_window(&self) -> Option<Retained<SettingsWindow>> {
        self.ivars().settings_window.borrow().clone()
    }

    pub fn take_settings_window(&self) -> Option<Retained<SettingsWindow>> {
        self.ivars().settings_window.take()
    }

    pub fn show_settings(&self) {
        let window = self.settings_window().unwrap_or_else(|| {
            let window = SettingsWindow::new(self);
            let own = &self.ivars().settings_window;
            own.replace(Some(window.clone()));
            window
        });
        window.show();
    }

    /// What the window with the settings shows is not true any more.
    pub fn settings_changed(&self) {
        if let Some(window) = self.settings_window() {
            window.refresh();
        }
        self.inner_changed(Inner::Welcome);
    }

    pub fn site_data_changed(&self) {
        if let Some(window) = self.settings_window() {
            window.find_data();
        }
    }

    /// Where the page is, and everything that sits on it.
    pub fn content(&self) -> &NSView {
        self.column().page_area()
    }
}

fn view(button: Retained<BarButton>) -> Retained<NSView> {
    Retained::into_super(button)
        .into_super()
        .into_super()
        .into_super()
}
