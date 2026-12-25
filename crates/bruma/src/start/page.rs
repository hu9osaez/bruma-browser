//! What a person sees in an empty tab: the time, a box to search, their sites and, if they want it, the weather.

use std::cell::{OnceCell, RefCell};

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, NSObjectProtocol, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use serde_json::{Value, json};

use bruma_core::history::site;
use bruma_core::newtab::background::Background;
use bruma_core::newtab::blocked_text;
use bruma_core::newtab::moment::Moment;
use bruma_core::newtab::tiles::{MOST, Tile};

use super::background::{Backdrop, is_dark, swatch};
use super::search_field::SearchField;
use super::tile::{self, TileButton};
use super::weather::Panel;
use super::{Action, Start};
use crate::browser::Browser;
use crate::browser::command::Command;
use crate::inner::InnerPage;
use crate::ui::button::{HandButton, HandPopUp};
use crate::ui::layout::{MARGIN, WISH, activate, column, label, middle};

/// Of the box to search, over the five tiles of a row.
pub const WIDTH: f64 = 580.0;
const IN_A_ROW: usize = 5;
/// Between what is at a corner and the sides of the page.
const CORNER: f64 = 14.0;
/// How late the clock may be, so that the system can wake up for several things at once.
const LATE: f64 = 1.0;

/// A tile with the picture of its icon.
type Shown = (Tile, Option<Vec<u8>>);

pub struct Ivars {
    browser: Retained<Browser>,
    parts: OnceCell<Parts>,
    /// The tiles on the screen. `None` before the first ones.
    shown: RefCell<Option<Vec<Shown>>>,
    /// Only while the page is in front.
    timer: RefCell<Option<Retained<NSTimer>>>,
    pub(super) panel: RefCell<Option<Panel>>,
}

pub(super) struct Parts {
    backdrop: Retained<Backdrop>,
    date: Retained<NSTextField>,
    hour: Retained<NSTextField>,
    greeting: Retained<NSTextField>,
    field: Retained<SearchField>,
    rows: Retained<NSStackView>,
    blocked: Retained<NSStackView>,
    blocked_text: Retained<NSTextField>,
    pub(super) chip: Retained<HandButton>,
    paint: Retained<HandPopUp>,
}

define_class!(
    // SAFETY: NSView has no subclassing requirements, and `NewTabView` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct NewTabView;

    unsafe impl NSObjectProtocol for NewTabView {}

    unsafe impl NSControlTextEditingDelegate for NewTabView {
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn key(&self, _control: &NSControl, _editor: &NSTextView, action: Sel) -> bool {
            action == sel!(cancelOperation:) && self.close_panel()
        }
    }

    unsafe impl NSTextFieldDelegate for NewTabView {}

    impl NewTabView {
        /// No click goes through it to the page of the web.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            self.close_panel();
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _event: &NSEvent) {}

        #[unsafe(method(resetCursorRects))]
        fn arrow(&self) {
            self.addCursorRect_cursor(self.bounds(), &NSCursor::arrowCursor());
        }

        #[unsafe(method(cancelOperation:))]
        fn cancel(&self, _sender: Option<&AnyObject>) {
            self.close_panel();
        }

        /// What a person left half done in one tab is not for another.
        #[unsafe(method(viewDidMoveToSuperview))]
        fn changed_tab(&self) {
            self.close_panel();
            if let Some(parts) = self.ivars().parts.get() {
                parts.field.clear();
                // SAFETY: AppKit calls it with the new place, which lives.
                if unsafe { self.superview() }.is_none() {
                    // A picture is too big to keep it for nobody.
                    parts.backdrop.show(Background::None, None);
                }
            }
        }

        /// Only the tab in front is in the window.
        #[unsafe(method(viewDidMoveToWindow))]
        fn moved(&self) {
            if self.window().is_some() {
                self.arrive();
            } else {
                self.stop_clock();
            }
        }

        #[unsafe(method(pressWeather:))]
        fn press_weather(&self, _sender: &AnyObject) {
            self.toggle_weather();
        }

        #[unsafe(method(chooseCity:))]
        fn choose_other_city(&self, _sender: &AnyObject) {
            self.choose_city();
        }

        #[unsafe(method(findCity:))]
        fn find_typed_city(&self, _sender: &AnyObject) {
            self.find_city();
        }

        #[unsafe(method(takeCity:))]
        fn take_found_city(&self, button: &NSButton) {
            self.take_city(button.tag() as usize);
        }

        #[unsafe(method(useLocation:))]
        fn use_own_location(&self, _sender: &AnyObject) {
            self.use_location();
        }

        #[unsafe(method(removeWeather:))]
        fn remove_weather(&self, _sender: &AnyObject) {
            self.close_panel();
            self.browser().change_city(None);
        }

        #[unsafe(method(openSource:))]
        fn open_source_of_weather(&self, _sender: &AnyObject) {
            self.open_source();
        }

        #[unsafe(method(paint:))]
        fn paint(&self, choice: &NSPopUpButton) {
            // The first one is the name of the button.
            let Some(index) = usize::try_from(choice.indexOfSelectedItem() - 1).ok() else {
                return;
            };
            let action = match Background::DRAWN.get(index) {
                Some(background) => Action::Paint(*background),
                None => Action::ChoosePicture,
            };
            self.browser().run_from_window(Command::Start(action));
        }
    }
);

/// The page of an empty tab that is not private. All of them say the same, so they share one view, which goes to the tab
/// in front: making another takes more time than all the rest of a new tab.
pub struct NewTab(Retained<NewTabView>);

impl NewTab {
    pub fn new(browser: &Browser) -> Self {
        let shared = browser.start().view.get_or_init(|| Self::draw(browser));
        Self(shared.clone())
    }

    fn draw(browser: &Browser) -> Retained<NewTabView> {
        let this = NewTabView::alloc(browser.mtm()).set_ivars(Ivars {
            browser: browser.retain(),
            parts: OnceCell::new(),
            shown: RefCell::default(),
            timer: RefCell::default(),
            panel: RefCell::default(),
        });
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<NewTabView> =
            unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        this.arrange();
        this
    }
}

impl InnerPage for NewTab {
    fn view(&self) -> &NSView {
        &self.0
    }

    fn refresh(&self) {
        // One that is behind does it when it comes to the front.
        if self.0.window().is_some() {
            self.0.refresh();
        }
    }

    fn search(&self) -> bool {
        self.0.parts().field.edit();
        true
    }

    fn state(&self) -> Value {
        self.0.state()
    }
}

impl NewTabView {
    pub(super) fn browser(&self) -> &Browser {
        &self.ivars().browser
    }

    fn start(&self) -> &Start {
        self.browser().start()
    }

    pub(super) fn parts(&self) -> &Parts {
        self.ivars().parts.get().expect("`new` makes them")
    }

    fn arrange(&self) {
        let mtm = self.mtm();
        self.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        let backdrop = Backdrop::new(mtm);
        // SAFETY: the weights are constants of AppKit.
        let (date, hour, greeting) = unsafe {
            (
                NSFont::systemFontOfSize_weight(15.0, NSFontWeightMedium),
                NSFont::monospacedDigitSystemFontOfSize_weight(76.0, NSFontWeightSemibold),
                NSFont::systemFontOfSize_weight(18.0, NSFontWeightMedium),
            )
        };
        let [date, hour, greeting] = [date, hour, greeting].map(|font| label("", &font, mtm));
        date.setTextColor(Some(&NSColor::secondaryLabelColor()));
        greeting.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let (field, search) = SearchField::new(self.browser());
        let rows = column(18.0, mtm);
        rows.setAlignment(NSLayoutAttribute::CenterX);
        let (blocked, blocked_text) = self.new_blocked();

        let content = column(0.0, mtm);
        content.setAlignment(NSLayoutAttribute::CenterX);
        for (view, space) in [
            (&*date as &NSView, 0.0),
            (&hour, 0.0),
            (&greeting, 28.0),
            (&search, 34.0),
            (&rows, 28.0),
            (&blocked, 0.0),
        ] {
            content.addArrangedSubview(view);
            content.setCustomSpacing_afterView(space, view);
        }
        activate(&[search
            .widthAnchor()
            .constraintEqualToAnchor(&content.widthAnchor())]);
        let scroll = middle(&content, WIDTH, mtm);
        let inside = scroll.documentView().expect("`middle` gives it one");

        let chip = HandButton::new("", self, sel!(pressWeather:), mtm);
        chip.setBezelStyle(NSBezelStyle::AccessoryBar);
        chip.setShowsBorderOnlyWhileMouseInside(true);
        chip.setImagePosition(NSCellImagePosition::ImageLeading);
        let paint = self.new_paint();
        for (view, place) in [
            (&*backdrop as &NSView, self as &NSView),
            (&scroll, self),
            (&chip, &inside),
            (&paint, &inside),
        ] {
            view.setTranslatesAutoresizingMaskIntoConstraints(false);
            place.addSubview(view);
        }
        for view in [&*backdrop as &NSView, &scroll] {
            activate(&[
                view.topAnchor().constraintEqualToAnchor(&self.topAnchor()),
                view.bottomAnchor()
                    .constraintEqualToAnchor(&self.bottomAnchor()),
                view.leadingAnchor()
                    .constraintEqualToAnchor(&self.leadingAnchor()),
                view.trailingAnchor()
                    .constraintEqualToAnchor(&self.trailingAnchor()),
            ]);
        }
        // They go with the rest of the page when the window is not tall enough for all of it.
        let end = inside.trailingAnchor();
        activate(&[
            chip.topAnchor()
                .constraintEqualToAnchor_constant(&inside.topAnchor(), CORNER),
            chip.trailingAnchor()
                .constraintEqualToAnchor_constant(&end, -CORNER),
            chip.leadingAnchor()
                .constraintGreaterThanOrEqualToAnchor_constant(&inside.leadingAnchor(), CORNER),
            paint
                .bottomAnchor()
                .constraintEqualToAnchor_constant(&inside.bottomAnchor(), -CORNER),
            paint
                .trailingAnchor()
                .constraintEqualToAnchor_constant(&end, -CORNER),
        ]);
        let parts = Parts {
            backdrop,
            date,
            hour,
            greeting,
            field,
            rows,
            blocked,
            blocked_text,
            chip,
            paint,
        };
        let _ = self.ivars().parts.set(parts);
    }

    fn new_blocked(&self) -> (Retained<NSStackView>, Retained<NSTextField>) {
        let mtm = self.mtm();
        let text = label("", &NSFont::systemFontOfSize(12.0), mtm);
        text.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let shield = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            ns_string!("shield.lefthalf.filled"),
            None,
        );
        let shield = NSImageView::imageViewWithImage(&shield.unwrap_or_default(), mtm);
        shield.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        shield.setAccessibilityElement(false);
        let row = NSStackView::new(mtm);
        row.setSpacing(6.0);
        row.addArrangedSubview(&shield);
        row.addArrangedSubview(&text);
        (row, text)
    }

    fn new_paint(&self) -> Retained<HandPopUp> {
        const NAME: &str = "Fondo";
        let drawn = Background::DRAWN.map(Background::title);
        let titles = [NAME]
            .into_iter()
            .chain(drawn)
            .chain(["Elegir una imagen…"]);
        let paint = HandPopUp::new(titles, self, sel!(paint:), self.mtm());
        paint.setPullsDown(true);
        paint.setBezelStyle(NSBezelStyle::AccessoryBar);
        paint.setShowsBorderOnlyWhileMouseInside(true);
        paint.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        if let Some(cell) = paint.cell()
            && let Some(cell) = cell.downcast_ref::<NSPopUpButtonCell>()
        {
            cell.setArrowPosition(NSPopUpArrowPosition::NoArrow);
        }
        paint.setAccessibilityLabel(Some(ns_string!("Fondo de la nueva pestaña")));
        let image =
            NSImage::imageWithSystemSymbolName_accessibilityDescription(ns_string!("photo"), None);
        if let Some(name) = paint.itemAtIndex(0) {
            name.setImage(image.as_deref());
        }
        paint
    }

    /// The page is in front of the person again, or for the first time.
    fn arrive(&self) {
        self.refresh();
        self.tick();
        self.browser().ask_weather();
        self.browser().look_for_sites();
    }

    fn refresh(&self) {
        let parts = self.parts();
        parts.field.refresh();
        self.show_background();
        self.show_tiles();
        self.show_weather();
        let blocked = blocked_text(self.start().kept().blocked());
        parts.blocked.setHidden(blocked.is_none());
        let blocked = blocked.unwrap_or_default();
        parts
            .blocked_text
            .setStringValue(&NSString::from_str(&blocked));
    }

    fn show_background(&self) {
        let background = self.start().kept().now().background;
        let picture = (background == Background::Picture)
            .then(|| self.browser().picture())
            .flatten();
        // Without its file there is nothing to put the light text on.
        // SAFETY: a constant of AppKit.
        let dark = unsafe { NSAppearanceNameDarkAqua };
        let look = picture.as_ref().map(|_| dark);
        self.setAppearance(look.and_then(NSAppearance::appearanceNamed).as_deref());
        self.parts().backdrop.show(background, picture);
        let is_dark = is_dark(self);
        for (index, item) in self.parts().paint.itemArray().iter().enumerate().skip(1) {
            let own = Background::DRAWN.get(index - 1).copied();
            let is_on = own.unwrap_or(Background::Picture) == background;
            item.setState(if is_on {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
            let colors = own.and_then(|own| own.colors(is_dark));
            item.setImage(colors.map(swatch).as_deref());
        }
    }

    fn show_tiles(&self) {
        let start = self.start();
        let tiles = start.kept().now().tiles(&start.used.borrow());
        let history = &self.browser().visits().history;
        let tiles = tiles.into_iter().map(|tile| {
            let icon = history.icon(site(&tile.address));
            (tile, icon)
        });
        let tiles: Vec<_> = tiles.collect();
        if self.ivars().shown.borrow().as_ref() == Some(&tiles) {
            return;
        }
        let browser = self.browser();
        let mut buttons: Vec<_> = tiles
            .iter()
            .map(|(tile, icon)| TileButton::new(browser, Some(tile), icon.as_deref()))
            .collect();
        if buttons.len() < MOST {
            buttons.push(TileButton::new(browser, None, None));
        }
        let rows = &self.parts().rows;
        for old in rows.arrangedSubviews() {
            old.removeFromSuperview();
        }
        for buttons in buttons.chunks(IN_A_ROW) {
            let row = NSStackView::new(self.mtm());
            row.setSpacing(MARGIN / 4.0);
            row.setDistribution(NSStackViewDistribution::FillEqually);
            for button in buttons {
                row.addArrangedSubview(button);
            }
            rows.addArrangedSubview(&row);
        }
        // In a narrow window all of them give up the same.
        for button in &buttons {
            let width = button.widthAnchor().constraintEqualToConstant(tile::WIDTH);
            width.setPriority(WISH);
            button.setContentCompressionResistancePriority_forOrientation(
                NSLayoutPriorityDefaultLow,
                NSLayoutConstraintOrientation::Horizontal,
            );
            activate(&[
                width,
                button
                    .widthAnchor()
                    .constraintEqualToAnchor(&buttons[0].widthAnchor()),
            ]);
        }
        self.ivars().shown.replace(Some(tiles));
    }

    /// Shows the time, and comes back at the next minute.
    fn tick(&self) {
        let now = now();
        let has_twelve = self.start().has_twelve_hours();
        let parts = self.parts();
        for (label, text) in [
            (&parts.date, now.date()),
            (&parts.hour, now.hour(has_twelve)),
            (&parts.greeting, now.greeting().into()),
        ] {
            label.setStringValue(&NSString::from_str(&text));
        }
        self.stop_clock();
        let this = Weak::new(self);
        let tick = RcBlock::new(move |_| {
            if let Some(this) = this.load() {
                this.tick();
            }
        });
        let wait = now.seconds_to_next_minute() as f64;
        // SAFETY: the main thread schedules the timer and runs it.
        let timer =
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(wait, false, &tick) };
        timer.setTolerance(LATE);
        self.ivars().timer.replace(Some(timer));
    }

    fn stop_clock(&self) {
        if let Some(timer) = self.ivars().timer.take() {
            timer.invalidate();
        }
    }

    fn state(&self) -> Value {
        let tiles = self.ivars().shown.borrow();
        let tiles = tiles.iter().flatten().map(|(tile, icon)| {
            json!({ "address": tile.address, "name": tile.name, "fixed": tile.is_fixed, "icon": icon.is_some() })
        });
        json!({
            "tiles": tiles.collect::<Vec<_>>(),
            "background": self.start().kept().now().background.name(),
            "blocked": self.start().kept().blocked(),
            "ticks": self.ivars().timer.borrow().is_some(),
        })
    }
}

/// Where the person is.
fn now() -> Moment {
    let units = NSCalendarUnit::Hour
        | NSCalendarUnit::Minute
        | NSCalendarUnit::Second
        | NSCalendarUnit::Weekday
        | NSCalendarUnit::Day
        | NSCalendarUnit::Month;
    let now = NSCalendar::currentCalendar().components_fromDate(units, &NSDate::now());
    let part = |part: NSInteger| usize::try_from(part).unwrap_or_default();
    Moment {
        hour: part(now.hour()),
        minute: part(now.minute()),
        second: part(now.second()),
        weekday: part(now.weekday()),
        day: part(now.day()),
        month: part(now.month()),
    }
}
