//! The page zoom button at the end of the address and the panel it opens.

use std::cell::{OnceCell, RefCell};
use std::ptr;

use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::WKWebView;

use bruma_core::language::percent;
use bruma_core::sites::zooms::step;

use super::{Browser, Command};
use crate::page::tab::{Page, extension_of, url_on_screen};
use crate::ui::button::HandButton;
use crate::ui::layout::{activate, popover_background};
use crate::ui::theme;
use crate::window::bar::{BarButton, closes_with, open_at};

const ACTIONS: [Command; 3] = [Command::ZoomOut, Command::ZoomIn, Command::ActualSize];

pub(super) struct Ivars {
    browser: OnceCell<Weak<Browser>>,
    button: OnceCell<Retained<BarButton>>,
    panel: RefCell<Option<ZoomPanel>>,
}

struct ZoomPanel {
    popover: Retained<NSPopover>,
    page: Weak<WKWebView>,
    level: Retained<NSTextField>,
    buttons: [Retained<HandButton>; ACTIONS.len()],
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and ZoomIndicator does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub(super) struct ZoomIndicator;

    impl ZoomIndicator {
        #[unsafe(method(toggleZoom:))]
        fn toggle(&self, sender: &BarButton) {
            if self.ivars().panel.borrow().as_ref().is_some_and(|panel| panel.popover.isShown()) {
                self.close();
                return;
            }
            let Some(browser) = self.browser() else { return };
            let Some(page) = zoom_page(&browser) else { return };
            let zoom = unsafe { page.pageZoom() };
            if zoom == 1.0 || sender.window().is_none() {
                return;
            }
            if browser.is_automated() {
                browser.window().orderFrontRegardless();
            }
            browser.window().layoutIfNeeded();
            let anchor = &browser.ivars().capsule;
            // The button leaves the capsule at 100%, but the capsule and the opening rect stay.
            let place = anchor.convertRect_fromView(sender.bounds(), Some(sender));
            let panel = ZoomPanel::new(self, &browser, &page);
            panel.refresh(zoom);
            open_at(&panel.popover, place, anchor);
            self.ivars().panel.replace(Some(panel));
        }

        #[unsafe(method(changeZoom:))]
        fn change(&self, sender: &HandButton) {
            let Some(browser) = self.browser() else { return };
            let Some(page) = zoom_page(&browser) else { return };
            let index = sender.tag() as usize;
            let here = self.ivars().panel.borrow().as_ref().is_some_and(|panel| {
                panel.shows(&page) && panel.buttons.get(index).is_some_and(|button| ptr::eq(&**button, sender))
            });
            if here {
                browser.run_from_window(ACTIONS[index].clone());
            }
        }
    }
);

impl ZoomIndicator {
    pub(super) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: OnceCell::new(),
            button: OnceCell::new(),
            panel: RefCell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }

    pub(super) fn connect_browser(&self, browser: &Browser) {
        let _ = self.ivars().browser.set(Weak::new(browser));
    }

    fn browser(&self) -> Option<Retained<Browser>> {
        self.ivars().browser.get()?.load()
    }

    pub(super) fn close(&self) {
        let panel = self.ivars().panel.take();
        if let Some(panel) = panel {
            panel.popover.close();
        }
    }

    /// The indicator is absent at actual size, even while the panel is still in use.
    pub(super) fn refresh(&self) -> Option<Retained<BarButton>> {
        let page = self.browser().and_then(|browser| zoom_page(&browser));
        let zoom = page.as_ref().map(|page| unsafe { page.pageZoom() });
        let keep = self.ivars().panel.borrow().as_ref().is_some_and(|panel| {
            let Some((page, zoom)) = page.as_ref().zip(zoom) else {
                return false;
            };
            if !panel.shows(page) {
                return false;
            }
            panel.refresh(zoom);
            true
        });
        if !keep {
            self.close();
        }
        let zoom = zoom.filter(|zoom| *zoom != 1.0)?;
        let button = self.ivars().button.get_or_init(|| {
            let button = BarButton::new(Some(self), sel!(toggleZoom:), self.mtm());
            button.setImagePosition(NSCellImagePosition::NoImage);
            button
        });
        button.setTitle(if zoom > 1.0 {
            ns_string!("+")
        } else {
            ns_string!("−")
        });
        let label = say!("address.zoom");
        button.setToolTip(Some(&label));
        button.setAccessibilityLabel(Some(&label));
        // SAFETY: a button's accessibility value may describe its current state as text.
        unsafe { button.setAccessibilityValue(Some(&zoom_text(zoom))) };
        Some(button.clone())
    }
}

impl ZoomPanel {
    fn new(target: &ZoomIndicator, browser: &Browser, page: &WKWebView) -> Self {
        let mtm = target.mtm();
        let level = theme::label(&zoom_text(5.0), mtm);
        // SAFETY: a constant of AppKit.
        let font = NSFont::monospacedDigitSystemFontOfSize_weight(theme::NOTE, unsafe {
            NSFontWeightRegular
        });
        level.setFont(Some(&font));
        level.setAlignment(NSTextAlignment::Center);
        level
            .widthAnchor()
            .constraintEqualToConstant(level.fittingSize().width)
            .setActive(true);

        let reset = t!("menu.view.actual_size");
        let buttons = [
            ("−", t!("menu.view.zoom_out")),
            ("+", t!("menu.view.zoom_in")),
            (reset.as_ref(), reset.clone()),
        ]
        .map(|(title, name)| {
            let button = HandButton::new(title, target, sel!(changeZoom:), mtm);
            let name = NSString::from_str(&name);
            button.setAccessibilityLabel(Some(&name));
            button.setToolTip(Some(&name));
            button
        });
        for (index, button) in buttons.iter().enumerate() {
            button.setTag(index as NSInteger);
        }

        let row = NSStackView::new(mtm);
        row.setAlignment(NSLayoutAttribute::CenterY);
        row.setSpacing(6.0);
        row.setEdgeInsets(NSEdgeInsets {
            top: 10.0,
            left: 12.0,
            bottom: 10.0,
            right: 12.0,
        });
        row.addArrangedSubview(&buttons[0]);
        row.addArrangedSubview(&level);
        row.addArrangedSubview(&buttons[1]);
        row.addArrangedSubview(&buttons[2]);
        row.setTranslatesAutoresizingMaskIntoConstraints(false);

        let back = popover_background(mtm);
        back.addSubview(&row);
        activate(&[
            row.leadingAnchor()
                .constraintEqualToAnchor(&back.leadingAnchor()),
            row.topAnchor().constraintEqualToAnchor(&back.topAnchor()),
        ]);
        let controller = NSViewController::new(mtm);
        controller.setView(&back);
        let popover = NSPopover::new(mtm);
        popover.setContentViewController(Some(&controller));
        popover.setContentSize(row.fittingSize());
        popover.setBehavior(closes_with(browser));
        Self {
            popover,
            page: Weak::new(page),
            level,
            buttons,
        }
    }

    fn shows(&self, page: &WKWebView) -> bool {
        self.popover.isShown() && self.page.load().as_deref() == Some(page)
    }

    fn refresh(&self, zoom: f64) {
        self.level.setStringValue(&zoom_text(zoom));
        self.buttons[0].setEnabled(step(zoom, false) != zoom);
        self.buttons[1].setEnabled(step(zoom, true) != zoom);
        self.buttons[2].setEnabled(zoom != 1.0);
    }
}

fn zoom_text(zoom: f64) -> Retained<NSString> {
    NSString::from_str(&percent(format_args!("{:.0}", 100.0 * zoom)))
}

fn zoom_page(browser: &Browser) -> Option<Page> {
    let front = browser.front();
    let awake = front.as_awake()?;
    if awake.is_own || awake.inner().is_some() || awake.going.is_some() || awake.reader.is_some() {
        return None;
    }
    let url = url_on_screen(&awake.page)?;
    (extension_of(Some(&url)).is_none() && url.scheme().as_deref() != Some(ns_string!("about")))
        .then(|| awake.page.clone())
}
