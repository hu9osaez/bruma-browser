//! A site in the new tab: its icon or its letter, and its name.

use std::cell::{Cell, OnceCell, RefCell};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2::{AnyThread, DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::address::Address;
use bruma_core::newtab::tiles::{Tile, letter};

use super::Action;
use crate::browser::Browser;
use crate::browser::command::Command;
use crate::history::visits::command_is_down;
use crate::ui::button::{HandButton, show_hand};
use crate::ui::shape::{draw_ring, has_keyboard};
use crate::ui::theme;

pub const WIDTH: f64 = 104.0;
const PLATE: f64 = 56.0;
const RADIUS: f64 = theme::CARD_RADIUS;
const ICON: f64 = 28.0;
/// Between the plate and the name.
const GAP: f64 = 6.0;

pub struct Ivars {
    browser: Retained<Browser>,
    tile: Option<Tile>,
    /// What the items of the last menu do. The tag of an item is its position here.
    offered: RefCell<Vec<Command>>,
    /// The button that opens the menu, for whoever does not think of the right click. It starts with the mouse.
    more: OnceCell<Retained<HandButton>>,
    hovered: Cell<bool>,
}

define_class!(
    // SAFETY: NSButton has no subclassing requirements, and `TileButton` does not implement `Drop`.
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct TileButton;

    impl TileButton {
        #[unsafe(method(resetCursorRects))]
        fn hand(&self) {
            show_hand(self);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            self.hover(true);
            if self.ivars().tile.is_some() {
                self.more().setHidden(false);
            }
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.hover(false);
            if let Some(more) = self.ivars().more.get() {
                more.setHidden(true);
            }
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

        #[unsafe(method(drawRect:))]
        fn draw(&self, dirty: NSRect) {
            let left = (self.bounds().size.width - PLATE) / 2.0;
            let plate = NSRect::new(NSPoint::new(left, 0.0), NSSize::new(PLATE, PLATE));
            let shape = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(plate, RADIUS, RADIUS);
            let veil = if self.isHighlighted() {
                Some(theme::PRESSED)
            } else {
                self.ivars().hovered.get().then_some(theme::VEIL)
            };
            for ink in [Some(theme::CARD), veil].into_iter().flatten() {
                theme::color(ink).setFill();
                shape.fill();
            }
            if theme::sight().more_contrast {
                let edge = NSInsetRect(plate, 0.5, 0.5);
                theme::color(theme::EDGE).setStroke();
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(edge, RADIUS, RADIUS).stroke();
            }
            let _: () = unsafe { msg_send![super(self), drawRect: dirty] };
            if has_keyboard(self) {
                draw_ring(plate, RADIUS);
            }
        }

        #[unsafe(method_id(menu))]
        fn right_menu(&self) -> Option<Retained<NSMenu>> {
            self.ivars().tile.as_ref().map(|tile| self.new_menu(tile))
        }

        #[unsafe(method(open:))]
        fn open(&self, _sender: &NSObject) {
            let Some(tile) = &self.ivars().tile else {
                return self.run(Command::Start(Action::Edit(None)));
            };
            let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
            let in_new_tab = event.is_some_and(|event| command_is_down(&event));
            self.ivars().browser.open_visited(&tile.address, in_new_tab);
        }

        #[unsafe(method(showMenu:))]
        fn show_menu(&self, button: &NSView) {
            if let Some(menu) = self.ivars().tile.as_ref().map(|tile| self.new_menu(tile)) {
                let below = NSPoint::new(0.0, button.bounds().size.height + 4.0);
                menu.popUpMenuPositioningItem_atLocation_inView(None, below, Some(button));
            }
        }

        #[unsafe(method(runOffered:))]
        fn run_offered(&self, item: &NSMenuItem) {
            let command = self.ivars().offered.borrow().get(item.tag() as usize).cloned();
            if let Some(command) = command {
                self.run(command);
            }
        }
    }
);

impl TileButton {
    pub fn new(browser: &Browser, tile: Option<&Tile>, icon: Option<&[u8]>) -> Retained<Self> {
        let mtm = browser.mtm();
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            tile: tile.cloned(),
            offered: RefCell::default(),
            more: OnceCell::new(),
            hovered: Cell::default(),
        });
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        let name = tile.map_or_else(|| t!("start.add"), |tile| tile.name.as_str().into());
        this.setBordered(false);
        this.setFocusRingType(NSFocusRingType::None);
        this.setTitle(&NSString::from_str(&name));
        this.setImage(Some(&picture(tile, icon)));
        this.setImagePosition(NSCellImagePosition::ImageAbove);
        this.setFont(Some(&NSFont::systemFontOfSize(theme::BASE)));
        this.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        let label = tile.map_or_else(|| t!("start.add_site"), |tile| tile.name.as_str().into());
        this.setAccessibilityLabel(Some(&NSString::from_str(&label)));
        if let Some(tile) = tile {
            this.setToolTip(Some(&NSString::from_str(&tile.address)));
        }
        // SAFETY: the owner is the view that has the area, and it takes the events of the mouse.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                NSTrackingAreaOptions::MouseEnteredAndExited
                    | NSTrackingAreaOptions::ActiveInKeyWindow
                    | NSTrackingAreaOptions::InVisibleRect,
                Some(&this),
                None,
            )
        };
        this.addTrackingArea(&area);
        // SAFETY: `TileButton` implements the action.
        unsafe {
            this.setTarget(Some(&this));
            this.setAction(Some(sel!(open:)));
        }
        this
    }

    fn hover(&self, is_over: bool) {
        self.ivars().hovered.set(is_over);
        NSView::setNeedsDisplay(self, true);
    }

    fn run(&self, command: Command) {
        // What it does can take this tile away.
        let browser = self.ivars().browser.clone();
        browser.run_from_window(command);
    }

    fn more(&self) -> &HandButton {
        self.ivars().more.get_or_init(|| {
            const SIDE: f64 = 22.0;
            let label = t!("start.options_of", name = self.title());
            let action = sel!(showMenu:);
            let more = HandButton::symbol("ellipsis", &label, self, action, self.mtm());
            more.setBezelStyle(NSBezelStyle::Circular);
            more.setControlSize(NSControlSize::Mini);
            more.setShowsBorderOnlyWhileMouseInside(false);
            // At the corner of the plate.
            let left = (self.bounds().size.width + PLATE) / 2.0 - SIDE / 2.0;
            let left = left.min(self.bounds().size.width - SIDE);
            more.setFrame(NSRect::new(
                NSPoint::new(left, 0.0),
                NSSize::new(SIDE, SIDE),
            ));
            self.addSubview(&more);
            more
        })
    }

    fn new_menu(&self, tile: &Tile) -> Retained<NSMenu> {
        let address = || tile.address.clone();
        let fix = if tile.is_fixed {
            ("menu.tile.release", Action::Release { address: address() })
        } else {
            let (old, name) = (None, tile.name.clone());
            let address = address();
            ("menu.tile.fix", Action::Fix { old, address, name })
        };
        let mut offered = vec![
            Some(fix),
            Some(("menu.tile.edit", Action::Edit(Some(address())))),
        ];
        offered.extend([
            Some(("menu.tile.remove", Action::Remove { address: address() })),
            None,
        ]);
        if self.ivars().browser.has_room_for_sites() {
            offered.push(Some(("menu.tile.add", Action::Edit(None))));
        }
        if self.ivars().browser.has_hidden_sites() {
            offered.push(Some(("menu.tile.restore", Action::Restore)));
        }
        let mut commands = Vec::new();
        let menu = NSMenu::new(self.mtm());
        let add = |title: &str, command: Command, commands: &mut Vec<Command>| {
            let item = NSMenuItem::new(self.mtm());
            item.setTitle(&say!(title));
            item.setTag(commands.len() as isize);
            // SAFETY: `TileButton` implements the action.
            unsafe {
                item.setTarget(Some(self));
                item.setAction(Some(sel!(runOffered:)));
            }
            menu.addItem(&item);
            commands.push(command);
        };
        if let Some(address) = Address::from_typed(&tile.address) {
            let open = Command::NewTab(Some(address));
            add("menu.tile.open", open, &mut commands);
            menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
        }
        for item in offered {
            match item {
                Some((title, action)) => add(title, Command::Start(action), &mut commands),
                None => menu.addItem(&NSMenuItem::separatorItem(self.mtm())),
            }
        }
        self.ivars().offered.replace(commands);
        menu
    }
}

/// A picture that `draw` makes each time that it is needed, with the colors that the system has then.
pub fn drawing(size: NSSize, draw: impl Fn(NSRect) + 'static) -> Retained<NSImage> {
    let draw = RcBlock::new(move |rect| {
        draw(rect);
        Bool::YES
    });
    NSImage::imageWithSize_flipped_drawingHandler(size, false, &draw)
}

/// The icon, or a letter, as big as the plate under it and the room that goes below.
fn picture(tile: Option<&Tile>, icon: Option<&[u8]>) -> Retained<NSImage> {
    let icon =
        icon.and_then(|icon| NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(icon)));
    let letter = tile.map_or_else(|| "+".into(), |tile| letter(&tile.name));
    drawing(NSSize::new(PLATE, PLATE + GAP), move |rect| {
        let square = NSRect::new(NSPoint::new(0.0, GAP), NSSize::new(PLATE, PLATE));
        debug_assert_eq!(rect.size.width, PLATE);
        if let Some(icon) = &icon {
            let corner = NSPoint::new((PLATE - ICON) / 2.0, GAP + (PLATE - ICON) / 2.0);
            icon.drawInRect(NSRect::new(corner, NSSize::new(ICON, ICON)));
        } else {
            write_in(&letter, theme::TITLE, &theme::second(), square);
        }
    })
}

/// In the middle of `square`.
fn write_in(text: &str, size: f64, color: &NSColor, square: NSRect) {
    // SAFETY: the weight is a constant of AppKit, and the names go with a font and a color.
    unsafe {
        let font = NSFont::systemFontOfSize_weight(size, NSFontWeightMedium);
        let look = NSDictionary::from_slices(
            &[NSFontAttributeName, NSForegroundColorAttributeName],
            &[&**font as &objc2::runtime::AnyObject, &**color],
        );
        let text = NSString::from_str(text);
        let own = text.sizeWithAttributes(Some(&look));
        let corner = NSPoint::new(
            square.origin.x + (square.size.width - own.width) / 2.0,
            square.origin.y + (square.size.height - own.height) / 2.0,
        );
        text.drawAtPoint_withAttributes(corner, Some(&look));
    }
}
