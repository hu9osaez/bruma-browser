//! The bar with the bookmarks of its folder, in a row below the address. There is none while it is hidden.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel,
};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_quartz_core::{CALayer, kCAFilterTrilinear};

use bruma_core::bookmarks::{BAR, Mark};
use bruma_core::history::site;
use bruma_core::settings::Side;

use crate::bookmarks::menu::{ICON, folder_image};
use crate::bookmarks::{Action, Behind};
use crate::browser::Browser;
use crate::history::visits::command_is_down;
use crate::ui::button::show_hand;
use crate::ui::shape;
use crate::ui::theme;

const HEIGHT: f64 = 28.0;
const BUTTON: f64 = 22.0;
const MARGIN: f64 = 8.0;
const GAP: f64 = 2.0;
const BEFORE_NAME: f64 = 3.0;
const MORE: f64 = 28.0;
const WIDEST: f64 = 170.0;

pub struct Ivars {
    browser: Retained<Browser>,
    holder: Retained<NSTitlebarAccessoryViewController>,
    buttons: RefCell<Vec<Retained<MarkButton>>>,
    /// How many of them are in sight.
    fits: Cell<usize>,
    more: Retained<MarkButton>,
    nothing: Retained<NSTextField>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum What {
    Page(Mark),
    Folder(Mark),
    More,
}

pub struct Button {
    what: What,
    /// AppKit takes the colors out of the pictures of its buttons in a window behind, so the icon of a site is over this one, in
    /// a view that is only a layer.
    icon: RefCell<Option<(Retained<NSView>, Retained<NSImage>)>>,
}

define_class!(
    // SAFETY: NSButton has no subclassing requirements, and `MarkButton` does not implement `Drop`.
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Button]
    pub struct MarkButton;

    impl MarkButton {
        #[unsafe(method(layout))]
        fn lay_out(&self) {
            let _: () = unsafe { msg_send![super(self), layout] };
            if let (Some((view, _)), Some(cell)) = (&*self.ivars().icon.borrow(), self.cell()) {
                let mut place = cell.imageRectForBounds(self.bounds());
                place.size = NSSize::new(ICON, ICON);
                // The name is a bit over the middle.
                place.origin.y = (BUTTON - ICON) / 2.0 - 2.0;
                view.setFrame(place);
            }
        }

        /// The icon takes no clicks.
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> Option<Retained<NSView>> {
            let hit: Option<Retained<NSView>> = unsafe { msg_send![super(self), hitTest: point] };
            let own: &NSView = self;
            hit.map(|_| own.retain())
        }

        #[unsafe(method(resetCursorRects))]
        fn hand(&self) {
            show_hand(self);
        }

        #[unsafe(method(becomeFirstResponder))]
        fn gets_keyboard(&self) -> bool {
            NSView::setNeedsDisplay(self, true);
            unsafe { msg_send![super(self), becomeFirstResponder] }
        }

        #[unsafe(method(resignFirstResponder))]
        fn loses_keyboard(&self) -> bool {
            NSView::setNeedsDisplay(self, true);
            unsafe { msg_send![super(self), resignFirstResponder] }
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            if event.buttonNumber() == 2 && self.mouse_inRect(point, self.bounds())
                && let Some(bar) = self.bar()
            {
                bar.press_middle(self.ivars().what);
            }
        }

        #[unsafe(method_id(menuForEvent:))]
        fn menu_for_event(&self, _event: &NSEvent) -> Option<Retained<NSMenu>> {
            self.bar().map(|bar| bar.menu_of(self.ivars().what))
        }
    }
);

impl MarkButton {
    fn bar(&self) -> Option<Retained<BookmarkBar>> {
        // SAFETY: the bar has the button.
        unsafe { self.superview() }?.downcast().ok()
    }

    fn show(&self, picture: Option<Retained<NSImage>>) {
        let icon = picture.as_ref().filter(|picture| !picture.isTemplate());
        let icon = icon.map(|icon| {
            // An empty one keeps its place, and the room before the name.
            let room = if self.title().is_empty() {
                0.0
            } else {
                BEFORE_NAME
            };
            let size = NSSize::new(ICON + room, ICON);
            let empty = NSImage::initWithSize(NSImage::alloc(), size);
            self.setImage(Some(&empty));
            let layer = CALayer::new();
            // SAFETY: a layer takes a picture, and the filter is a constant of the system.
            unsafe {
                layer.setContents(Some(icon));
                layer.setMinificationFilter(kCAFilterTrilinear);
            }
            let view = NSView::new(self.mtm());
            view.setLayer(Some(&layer));
            view.setWantsLayer(true);
            self.addSubview(&view);
            (view, icon.clone())
        });
        if icon.is_none() {
            self.setImage(picture.as_deref());
        }
        if let Some((old, _)) = self.ivars().icon.replace(icon) {
            old.removeFromSuperview();
        }
        self.setNeedsLayout(true);
    }

    /// For an automated run.
    pub fn picture(&self) -> Option<Retained<NSImage>> {
        let icon = self.ivars().icon.borrow().clone();
        icon.map(|(_, icon)| icon).or_else(|| self.image())
    }
}

define_class!(
    // SAFETY: NSView has no subclassing requirements, and `BookmarkBar` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct BookmarkBar;

    unsafe impl NSObjectProtocol for BookmarkBar {}

    impl BookmarkBar {
        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            let old = self.frame().size;
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            if size != old {
                self.place();
            }
        }

        #[unsafe(method_id(menuForEvent:))]
        fn menu_for_event(&self, _event: &NSEvent) -> Option<Retained<NSMenu>> {
            Some(self.browser().bookmarks().menus().menu_in_bar(None))
        }

        #[unsafe(method(press:))]
        fn press(&self, button: &MarkButton) {
            let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
            let behind = event.is_some_and(|event| command_is_down(&event));
            match button.ivars().what {
                What::Page(id) => self.open(id, behind),
                what => {
                    let menu = self.menu_below(what);
                    let corner = NSPoint::new(0.0, if button.isFlipped() { BUTTON + 4.0 } else { -4.0 });
                    menu.popUpMenuPositioningItem_atLocation_inView(None, corner, Some(button));
                }
            }
        }
    }

);

impl Browser {
    /// Shows the bar when the settings say so, and lets go of it when they do not.
    pub fn place_bookmark_bar(&self) {
        let marks = self.bookmarks();
        let old = marks.bar.take();
        if let Some(old) = old {
            let holder = &old.ivars().holder;
            holder.removeFromParentViewController();
            holder.setView(&NSView::new(self.mtm()));
        }
        let (shows, side) = {
            let now = self.settings().now();
            (now.shows_bookmarks, now.side)
        };
        if shows {
            let bar = BookmarkBar::new(self);
            let holder = &bar.ivars().holder;
            if side == Side::Top {
                // It stays in full screen with the address.
                holder.setFullScreenMinHeight(HEIGHT);
            }
            self.window().addTitlebarAccessoryViewController(holder);
            marks.bar.replace(Some(bar));
        }
        self.place_column();
    }
}

impl BookmarkBar {
    fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        let nothing = theme::label(&say!("bookmarks.bar_empty"), mtm);
        nothing.setTextColor(Some(&theme::second()));
        nothing.setFont(Some(&NSFont::systemFontOfSize(theme::NOTE)));
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            holder: NSTitlebarAccessoryViewController::new(mtm),
            buttons: RefCell::default(),
            fits: Cell::new(0),
            more: new_button(What::More, "»", &t!("bookmarks.more"), mtm),
            nothing,
        });
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(0.0, HEIGHT));
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        let iv = this.ivars();
        // SAFETY: the bar has the button and implements its action.
        unsafe { iv.more.setTarget(Some(&this)) };
        this.addSubview(&iv.more);
        this.addSubview(&iv.nothing);
        this.setAccessibilityElement(true);
        // SAFETY: the role is a constant of AppKit.
        this.setAccessibilityRole(Some(unsafe { NSAccessibilityToolbarRole }));
        this.setAccessibilityLabel(Some(&say!("bookmarks.bar")));
        iv.holder.setLayoutAttribute(NSLayoutAttribute::Bottom);
        iv.holder.setView(&this);
        this.place();
        this
    }

    fn browser(&self) -> &Browser {
        &self.ivars().browser
    }

    pub fn refresh(&self) {
        let old = self.ivars().buttons.take();
        for button in old {
            button.removeFromSuperview();
        }
        self.place();
    }

    /// Bruma kept another icon of a site. The buttons stay, because the pointer may be over one.
    pub fn icon_changed(&self, changed: &str) {
        let browser = self.browser();
        for button in self.ivars().buttons.borrow().iter() {
            let What::Page(id) = button.ivars().what else {
                continue;
            };
            let tree = browser.bookmarks().kept.now();
            let address = tree.get(id).and_then(|node| node.address());
            if let Some(address) = address.filter(|address| site(address) == changed) {
                button.show(browser.picture_of(address));
            }
        }
        self.place();
    }

    fn place(&self) {
        let iv = self.ivars();
        let count = iv.browser.bookmarks().kept.now().roots()[0].inside().len();
        let room = self.bounds().size.width - 2.0 * MARGIN;
        let widths = (0..count).map(|index| {
            let made = iv.buttons.borrow().get(index).cloned();
            let button = made.unwrap_or_else(|| self.add(index));
            button.intrinsicContentSize().width.min(WIDEST)
        });
        let mut starts = Vec::new();
        let fits = fitting(widths, room, &mut starts);
        let buttons = iv.buttons.borrow().clone();
        let y = (HEIGHT - BUTTON) / 2.0;
        let place = |view: &NSView, x: f64, width: f64| {
            let origin = NSPoint::new(MARGIN + x, y);
            view.setFrame(NSRect::new(origin, NSSize::new(width, BUTTON)));
        };
        for (index, button) in buttons.iter().enumerate() {
            button.setHidden(index >= fits);
            if let Some((x, width)) = starts.get(index) {
                place(button, *x, *width);
            }
        }
        iv.fits.set(fits);
        iv.more.setHidden(fits == count);
        let end = fits.checked_sub(1).map_or(0.0, |last| {
            let (x, width) = starts[last];
            x + width + GAP
        });
        place(&iv.more, end, MORE);
        iv.nothing.setHidden(count > 0);
        place(&iv.nothing, 4.0, room.max(0.0));
        iv.nothing
            .setFrameOrigin(NSPoint::new(MARGIN + 4.0, y - 3.0));
    }

    /// Makes the button of the bookmark at a position of the folder.
    fn add(&self, index: usize) -> Retained<MarkButton> {
        let (what, name, hint, picture) = {
            let tree = self.browser().bookmarks().kept.now();
            let node = &tree.roots()[0].inside()[index];
            let (name, label) = (node.name.clone(), node.label());
            match node.address() {
                Some(address) => {
                    let hint = if address == label {
                        address.into()
                    } else {
                        format!("{name}\n{address}")
                    };
                    let picture = self.browser().picture_of(address);
                    (What::Page(node.id), name, hint, picture)
                }
                None => (What::Folder(node.id), name, label.into(), folder_image()),
            }
        };
        let button = new_button(what, &name, &hint, self.mtm());
        button.show(picture);
        button.setImagePosition(if name.is_empty() {
            NSCellImagePosition::ImageOnly
        } else {
            NSCellImagePosition::ImageLeading
        });
        // SAFETY: the bar has the button and implements its action.
        unsafe { button.setTarget(Some(self)) };
        self.addSubview(&button);
        self.ivars().buttons.borrow_mut().push(button.clone());
        button
    }

    /// Where the editor of a bookmark goes: its own button, or the one with the rest. Any change makes the buttons again.
    pub fn place_of(&self, id: Mark) -> Option<NSRect> {
        let iv = self.ivars();
        let (folder, index) = iv.browser.bookmarks().kept.now().place(id)?;
        if folder != BAR {
            return None;
        }
        let own = iv.buttons.borrow().get(index).cloned();
        let own = own.filter(|_| index < iv.fits.get());
        Some(own.unwrap_or_else(|| iv.more.clone()).frame())
    }

    fn open(&self, id: Mark, behind: bool) {
        let behind = if behind { Behind::Yes } else { Behind::No };
        self.browser()
            .bookmarks()
            .menus()
            .run(Action::Open(id, behind));
    }

    fn press_middle(&self, what: What) {
        match what {
            What::Page(id) => self.open(id, true),
            What::Folder(id) => self.browser().bookmarks().menus().run(Action::OpenAll(id)),
            What::More => (),
        }
    }

    fn menu_of(&self, what: What) -> Retained<NSMenu> {
        let id = match what {
            What::Page(id) | What::Folder(id) => Some(id),
            What::More => None,
        };
        self.browser().bookmarks().menus().menu_in_bar(id)
    }

    /// What a folder or the last button opens.
    fn menu_below(&self, what: What) -> Retained<NSMenu> {
        let menus = self.browser().bookmarks().menus();
        match what {
            What::Page(id) | What::Folder(id) => menus.menu_of_folder(id),
            What::More => menus.menu_of_rest(self.ivars().fits.get()),
        }
    }
}

/// Adds where each one starts and its width while there is room, and returns how many fit. When not all of them do, there
/// is room for the button with the rest.
fn fitting(
    widths: impl IntoIterator<Item = f64>,
    room: f64,
    starts: &mut Vec<(f64, f64)>,
) -> usize {
    let mut end = 0.0;
    let mut before_more = 0;
    for width in widths {
        if end + width > room {
            return before_more;
        }
        starts.push((end, width));
        end += width + GAP;
        if end + MORE <= room {
            before_more = starts.len();
        }
    }
    starts.len()
}

fn new_button(what: What, name: &str, hint: &str, mtm: MainThreadMarker) -> Retained<MarkButton> {
    let this = MarkButton::alloc(mtm).set_ivars(Button {
        what,
        icon: RefCell::default(),
    });
    // SAFETY: the signature of NSView's initializer. Whoever gets the button gives it a target with this action.
    let button: Retained<MarkButton> = unsafe {
        let button: Retained<MarkButton> = msg_send![super(this), init];
        shape::veil(&button);
        button.setAction(Some(sel!(press:)));
        button
    };
    button.setBezelStyle(NSBezelStyle::Toolbar);
    button.setShowsBorderOnlyWhileMouseInside(true);
    button.setControlSize(NSControlSize::Small);
    button.setFont(Some(&NSFont::systemFontOfSize(theme::BASE)));
    button.setTitle(&NSString::from_str(name));
    button.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    button.setContentTintColor(Some(&theme::text()));
    button.setToolTip(Some(&NSString::from_str(hint)));
    if !matches!(what, What::Page(_)) {
        button.sendActionOn(NSEventMask::LeftMouseDown);
        button.setAccessibilityRole(Some(unsafe { NSAccessibilityMenuButtonRole }));
    }
    if what == What::More || name.is_empty() {
        button.setAccessibilityLabel(Some(&NSString::from_str(hint)));
    }
    button
}

/// For an automated run.
impl BookmarkBar {
    /// The buttons in sight, and how many bookmarks there are after them.
    pub fn shown(&self) -> (Vec<Retained<MarkButton>>, usize) {
        let iv = self.ivars();
        let fits = iv.fits.get();
        let all = iv.browser.bookmarks().kept.now().roots()[0].inside().len();
        let buttons = iv.buttons.borrow();
        (buttons.iter().take(fits).cloned().collect(), all - fits)
    }

    /// The button at a position. After the last one comes the one with the rest.
    fn button_at(&self, index: usize) -> Option<Retained<MarkButton>> {
        let iv = self.ivars();
        if index == iv.fits.get() && !iv.more.isHidden() {
            return Some(iv.more.clone());
        }
        let button = iv.buttons.borrow().get(index).cloned();
        button.filter(|button| !button.isHidden())
    }

    /// Presses it as a real mouse does. Returns false when there is none, or when it opens a menu.
    pub fn press_at(&self, index: usize, command: bool, middle: bool) -> bool {
        let Some(button) = self.button_at(index) else {
            return false;
        };
        let What::Page(_) = button.ivars().what else {
            if middle {
                self.press_middle(button.ivars().what);
            }
            return middle;
        };
        let size = button.bounds().size;
        let middle_point = NSPoint::new(size.width / 2.0, size.height / 2.0);
        let flags = if command {
            NSEventModifierFlags::Command
        } else {
            NSEventModifierFlags::empty()
        };
        let event = |kind| {
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind,
                button.convertPoint_toView(middle_point, None),
                flags,
                NSProcessInfo::processInfo().systemUptime(),
                self.browser().window().windowNumber(),
                None,
                0,
                1,
                1.0,
            )
            .expect("a mouse event")
        };
        if middle {
            // An event made like this one has no button number.
            self.press_middle(button.ivars().what);
            return true;
        }
        let app = NSApplication::sharedApplication(self.mtm());
        app.postEvent_atStart(&event(NSEventType::LeftMouseUp), true);
        app.postEvent_atStart(&event(NSEventType::LeftMouseDown), true);
        true
    }

    /// What it opens, or what a right click on it offers.
    pub fn menu_at(&self, index: usize, is_right: bool) -> Option<Retained<NSMenu>> {
        let what = self.button_at(index)?.ivars().what;
        Some(if is_right {
            self.menu_of(what)
        } else {
            self.menu_below(what)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_button_has_room_when_not_all_fit() {
        let fits = |count, room| {
            let mut starts = Vec::new();
            fitting(vec![100.0; count], room, &mut starts)
        };
        assert_eq!(fits(0, 50.0), 0);
        assert_eq!(fits(1, 50.0), 0);
        // All of them fit without the last button.
        assert_eq!(fits(2, 202.0), 2);
        assert_eq!(fits(3, 202.0), 1);
        assert_eq!(fits(3, 231.0), 1);
        assert_eq!(fits(3, 232.0), 2);
        assert_eq!(fits(3, -10.0), 0);
        let mut starts = Vec::new();
        fitting([10.0, 20.0], 100.0, &mut starts);
        assert_eq!(starts, [(0.0, 10.0), (12.0, 20.0)]);
    }

    /// Names that nobody would see do not get a button.
    #[test]
    fn stops_at_the_first_one_that_does_not_fit() {
        let mut asked = 0;
        let widths = (0..1000).map(|_| {
            asked += 1;
            100.0
        });
        fitting(widths, 350.0, &mut Vec::new());
        assert_eq!(asked, 4);
    }
}
