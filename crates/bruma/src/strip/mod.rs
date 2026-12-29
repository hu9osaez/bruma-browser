//! The strip with the tabs and the chips of their groups. It shows what the browser says and sends it commands, and
//! knows nothing about pages. `layout` decides where everything goes.

pub mod cell;
pub mod drag;
mod grid;
pub mod group_editor;
pub mod menu;
pub mod picture;

use std::borrow::Cow;
use std::cell::{Cell as Slot, OnceCell, RefCell};
use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel,
};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::tabs::layout::{Chip, Item, Layout, Measures, Placed, lines};
use bruma_core::tabs::{Group, GroupId};
use bruma_paint::gpui_port::Painted;

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::strip::cell::{Cell, Quiet, chip_size};
use crate::strip::drag::Press;
use crate::strip::grid::Grid;
use crate::strip::group_editor::GroupEditor;
use crate::strip::picture::{
    Colors, Face, Line, Look, Mark, Picture, Plus, Sound, Symbols, Thing, Touch,
};
use crate::ui::spoken::Spoken;
use crate::ui::theme;

const HEIGHT: f64 = 36.0;
const TAB: f64 = 28.0;
const TOP: f64 = 4.0;
const CHIP: f64 = 24.0;
const SEPARATOR: f64 = 16.0;
/// The line of a group, right below its tabs.
const LINE: f64 = 2.0;
const PLUS: f64 = 28.0;
const ROW: Measures = Measures {
    margin: 8.0,
    gap: 4.0,
    // The least has room for the close button and the start of the title.
    tab: (76.0, 220.0),
    pinned: 36.0,
    plus: PLUS,
    free: 40.0,
};
const COLUMN_TAB: f64 = 28.0;
fn column() -> Measures {
    Measures {
        margin: 8.0,
        gap: 2.0,
        tab: (COLUMN_TAB, COLUMN_TAB),
        pinned: 24.0,
        plus: COLUMN_TAB,
        free: 8.0,
    }
}
/// From the sides of the column to what is in it.
const SIDE: f64 = 8.0;
/// The tabs of a group leave room for its line.
const INDENT: f64 = 10.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub tabs: Vec<Title>,
    /// The group of each tab.
    pub own: Vec<Option<GroupId>>,
    pub pinned: usize,
    pub groups: Vec<Group>,
    pub active: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Title {
    /// The same for a tab wherever it goes, and different for each.
    pub key: usize,
    pub text: String,
    pub asleep: bool,
    pub loading: bool,
    /// Its page waits for an answer.
    pub asks: bool,
    pub private: bool,
    pub mark: Mark,
    pub sound: Sound,
    /// The host of its page over http or https, and whether it is muted for tabs like this one.
    pub site: Option<(String, bool)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Tab(usize),
    Chip(GroupId),
}

pub struct Ivars {
    browser: OnceCell<Retained<Browser>>,
    /// All that a person sees. The other views are for the pointer, the keyboard and VoiceOver.
    picture: Painted<Picture>,
    colors: Slot<Colors>,
    /// What scrolls. It cuts what does not fit.
    lane: Retained<Lane>,
    plus: OnceCell<Retained<Quiet>>,
    /// The part without tabs, where the window has its title bar.
    free: Retained<NSView>,
    grid: RefCell<Grid>,
    /// From top to bottom instead of from left to right.
    is_column: Slot<bool>,
    cells: RefCell<Vec<(Key, Retained<Cell>)>>,
    shown: RefCell<Shown>,
    layout: RefCell<Layout>,
    scroll: Slot<f64>,
    hovered: Slot<Option<Item>>,
    /// The most that a tab measures after somebody closed one with the pointer and until it leaves, so that the next one
    /// comes under it.
    held: Slot<Option<f64>>,
    pub press: RefCell<Option<Press>>,
    /// What the items of the open menu do, by their tags.
    pub offered: RefCell<Vec<Command>>,
    /// Starts with its first use.
    editor: Spoken<Retained<GroupEditor>>,
}

define_class!(
    /// The part of the strip with the tabs.
    // SAFETY: NSView has no subclassing requirements, and `Lane` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    pub struct Lane;

    impl Lane {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn moves_window(&self) -> bool {
            false
        }
    }
);

define_class!(
    // SAFETY: NSView has no subclassing requirements, and `Strip` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Strip;

    unsafe impl NSObjectProtocol for Strip {}

    impl Strip {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(setFrameSize:))]
        fn set_size(&self, size: NSSize) {
            let old = self.frame().size;
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            if old != size {
                self.fit();
            }
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn moves_window(&self) -> bool {
            false
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        /// Takes the clicks of the tabs and the chips. The buttons and the free part keep theirs.
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> Option<Retained<NSView>> {
            let hit: Option<Retained<NSView>> = unsafe { msg_send![super(self), hitTest: point] };
            hit.map(|view| {
                let has_its_own = view.downcast_ref::<Quiet>().is_some() || view == self.ivars().free;
                if has_its_own { view } else { self.retain().into_super() }
            })
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if !self.press(self.along(event)) {
                // The free part: the title bar knows what to do with one click and with two.
                let _: () = unsafe { msg_send![super(self), mouseDown: event] };
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.follow(self.along(event));
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            if !self.release() {
                let _: () = unsafe { msg_send![super(self), mouseUp: event] };
            }
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            if event.buttonNumber() == 2 {
                self.close_at(self.along(event));
            }
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.hover(self.item_at(self.along(event)));
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            self.hover(self.item_at(self.along(event)));
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.hover(None);
            if self.ivars().held.take().is_some() {
                self.measure();
                self.limit_scroll();
                self.place(true);
            }
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let (x, y) = (event.scrollingDeltaX(), event.scrollingDeltaY());
            let delta = if x.abs() > y.abs() { x } else { y };
            let delta = if event.hasPreciseScrollingDeltas() { delta } else { delta * 10.0 };
            self.scroll_by(-delta);
            self.hover(self.item_at(self.along(event)));
        }

        #[unsafe(method_id(menuForEvent:))]
        fn menu_for(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
            match self.item_at(self.along(event)) {
                Some(item) => self.menu_of(item),
                None => Some(self.empty_menu()),
            }
        }

        /// From the keyboard or VoiceOver.
        #[unsafe(method(pressCell:))]
        fn press_cell(&self, cell: &Cell) {
            match self.item_of(cell) {
                Some(Item::Tab(index)) => self.run(Command::SelectTab(index)),
                Some(Item::Chip(id)) => self.run(Command::ToggleGroup(id)),
                None => {}
            }
        }

        #[unsafe(method(openMenuOf:))]
        fn open_menu_of(&self, cell: &Cell) {
            if let Some(menu) = self.item_of(cell).and_then(|item| self.menu_of(item)) {
                let below = NSPoint::new(0.0, cell.bounds().size.height);
                menu.popUpMenuPositioningItem_atLocation_inView(None, below, Some(cell));
            }
        }

        #[unsafe(method(closeTab:))]
        fn close_tab(&self, button: &Quiet) {
            // SAFETY: a view that is in the window.
            let cell = unsafe { button.superview() }.and_then(|view| view.downcast::<Cell>().ok());
            if let Some(Item::Tab(index)) = cell.and_then(|cell| self.item_of(&cell)) {
                self.close(index);
            }
        }

        #[unsafe(method(repaint:))]
        fn repaint(&self, _button: &NSButton) {
            self.place(false);
        }

        #[unsafe(method(focusBefore:))]
        fn focus_before(&self, cell: &Cell) {
            self.focus_next_to(cell, false);
        }

        #[unsafe(method(focusAfter:))]
        fn focus_after(&self, cell: &Cell) {
            self.focus_next_to(cell, true);
        }

        /// AppKit does not say the look that the window opens with.
        #[unsafe(method(viewDidMoveToWindow))]
        fn moved(&self) {
            self.ivars().colors.set(colors(&self.effectiveAppearance()));
            self.refresh_grid();
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn backing_changed(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidChangeBackingProperties] };
            self.refresh_grid();
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn look_changed(&self) {
            self.ivars().colors.set(colors(&self.effectiveAppearance()));
            self.place(false);
        }

        #[unsafe(method(newTab:))]
        fn new_tab(&self, _sender: &AnyObject) {
            self.run(Command::NewTab(None));
        }

        #[unsafe(method(runMenuItem:))]
        fn run_menu_item(&self, item: &NSMenuItem) {
            self.run_offered(item.tag() as usize);
        }
    }
);

impl Strip {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: the signature of NSView's initializer.
        let lane: Retained<Lane> = unsafe { msg_send![Lane::alloc(mtm), init] };
        lane.setClipsToBounds(true);
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: OnceCell::new(),
            picture: Painted::new(Symbols, mtm),
            colors: Slot::default(),
            lane,
            plus: OnceCell::new(),
            free: NSView::new(mtm),
            grid: RefCell::default(),
            is_column: Slot::default(),
            cells: RefCell::default(),
            shown: RefCell::default(),
            layout: RefCell::default(),
            scroll: Slot::default(),
            hovered: Slot::default(),
            held: Slot::default(),
            press: RefCell::default(),
            offered: RefCell::default(),
            editor: Spoken::default(),
        });
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(0.0, HEIGHT));
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        let iv = this.ivars();
        let plus = Quiet::new(&t!("common.new_tab"), &this, sel!(newTab:), mtm);
        this.addSubview(&iv.picture.canvas);
        this.addSubview(&iv.lane);
        this.addSubview(&iv.free);
        this.addSubview(&plus);
        let _ = iv.plus.set(plus);
        // SAFETY: a role that AppKit defines.
        this.setAccessibilityRole(Some(unsafe { NSAccessibilityTabGroupRole }));
        this.setAccessibilityLabel(Some(&say!("strip.title")));
        this.setAccessibilityElement(true);
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveInActiveApp
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the strip handles these events.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(&this),
                None,
            )
        };
        this.addTrackingArea(&area);
        this
    }

    /// Nobody touches the strip before this.
    pub fn connect_browser(&self, browser: &Browser) {
        let _ = self.ivars().browser.set(browser.retain());
    }

    pub fn browser(&self) -> &Browser {
        self.ivars().browser.get().expect("the browser is open")
    }

    pub fn run(&self, command: Command) {
        self.browser().run_from_window(command);
    }

    /// Opens the name and the color of a group under its chip.
    pub fn edit_group(&self, id: GroupId) {
        let group = self.group(id);
        let cell = self.cell(Key::Chip(id));
        if let Some((group, cell)) = group.zip(cell) {
            self.scroll_to(Item::Chip(id));
            let new = || GroupEditor::new(self.browser());
            self.ivars().editor.get_or_make(new).open(&group, &cell);
        }
    }

    /// Before Bruma speaks another language.
    pub fn close_editor(&self) {
        if let Some(editor) = self.ivars().editor.get() {
            editor.follow(&[]);
        }
    }

    /// Writes everything again in the language of now.
    pub fn speak(&self) {
        let iv = self.ivars();
        self.setAccessibilityLabel(Some(&say!("strip.title")));
        if let Some(plus) = iv.plus.get() {
            plus.name(&t!("common.new_tab"));
        }
        for (_, cell) in iv.cells.take() {
            cell.removeFromSuperview();
        }
        let shown = iv.shown.take();
        self.show(shown);
    }

    pub fn show(&self, shown: Shown) {
        let iv = self.ivars();
        if *iv.shown.borrow() == shown {
            return;
        }
        let was_in_sight = {
            let front = Item::Tab(iv.shown.borrow().active);
            iv.layout.borrow().is_in_sight(front, iv.scroll.get())
        };
        let old = iv.shown.replace(shown.clone());
        if !shown.has_the_order_of(&old) {
            // What moves is not where it was any more, and neither is the tab of an open menu.
            self.forget_press();
            iv.offered.take();
        }
        self.keep_cells(&shown);
        for (key, cell) in self.cells() {
            let (label, help) = shown.explain(key);
            cell.explain(&label, &help);
        }
        self.measure();
        if was_in_sight || shown.front() != old.front() {
            self.aim(Item::Tab(shown.active));
        } else {
            self.limit_scroll();
        }
        self.place(true);
        if let Some(editor) = iv.editor.get() {
            editor.follow(&shown.groups);
        }
    }

    /// One cell per tab and per group, and no others.
    fn keep_cells(&self, shown: &Shown) {
        let iv = self.ivars();
        let tabs = shown.tabs.iter().map(|title| Key::Tab(title.key));
        let chips = shown.groups.iter().map(|group| Key::Chip(group.id));
        let keys: Vec<_> = chips.chain(tabs).collect();
        let mut old = iv.cells.take();
        let mut cells = Vec::with_capacity(keys.len());
        for key in keys {
            let own = old.iter().position(|(own, _)| *own == key);
            let cell = own.map_or_else(|| self.new_cell(key), |own| old.swap_remove(own).1);
            cells.push((key, cell));
        }
        for (_, cell) in old {
            // One that goes asks the strip for nothing more.
            // SAFETY: without a target there is nobody to ask.
            unsafe { cell.setTarget(None) };
            cell.removeFromSuperview();
        }
        iv.cells.replace(cells);

        let order = shown.order().into_iter();
        let mut children: Vec<Retained<AnyObject>> = order
            .filter_map(|key| self.cell(key))
            .map(|cell| {
                cell.into_super()
                    .into_super()
                    .into_super()
                    .into_super()
                    .into()
            })
            .collect();
        children.extend(iv.plus.get().map(|plus| {
            let plus: Retained<NSButton> = plus.clone().into_super();
            plus.into_super().into_super().into_super().into()
        }));
        // SAFETY: all of them are elements of accessibility.
        unsafe { self.setAccessibilityChildren(Some(&NSArray::from_retained_slice(&children))) };
    }

    fn new_cell(&self, key: Key) -> Retained<Cell> {
        let mtm = self.mtm();
        let close = matches!(key, Key::Tab(_))
            .then(|| Quiet::new(&t!("strip.close"), self, sel!(closeTab:), mtm));
        let cell = Cell::new(close, self, mtm);
        self.ivars().lane.addSubview(&cell);
        cell
    }

    fn cells(&self) -> Vec<(Key, Retained<Cell>)> {
        self.ivars().cells.borrow().clone()
    }

    fn cell(&self, key: Key) -> Option<Retained<Cell>> {
        let cells = self.ivars().cells.borrow();
        let found = cells.iter().find(|(own, _)| *own == key);
        found.map(|(_, cell)| cell.clone())
    }

    fn cell_of(&self, item: Item) -> Option<Retained<Cell>> {
        let key = self.ivars().shown.borrow().key(item)?;
        self.cell(key)
    }

    /// Past each end is nothing more.
    fn focus_next_to(&self, cell: &Cell, is_after: bool) {
        let item = self.item_of(cell);
        let shown = self.shown();
        let order = shown.order();
        let place = item.and_then(|item| {
            let key = shown.key(item)?;
            order.iter().position(|own| *own == key)
        });
        let next = place.and_then(|place| match is_after {
            true => order.get(place + 1),
            false => place.checked_sub(1).map(|before| &order[before]),
        });
        let next = next.and_then(|key| Some((shown.item(*key)?, self.cell(*key)?)));
        if let (Some((item, cell)), Some(window)) = (next, self.window()) {
            self.scroll_to(item);
            window.makeFirstResponder(Some(&cell));
        }
    }

    fn item_of(&self, cell: &Cell) -> Option<Item> {
        let cells = self.ivars().cells.borrow();
        let (key, _) = cells.iter().find(|(_, own)| ptr::eq(&**own, cell))?;
        self.ivars().shown.borrow().item(*key)
    }

    pub fn group(&self, id: GroupId) -> Option<Group> {
        let shown = self.ivars().shown.borrow();
        shown.groups.iter().find(|group| group.id == id).cloned()
    }

    pub fn close_at(&self, point: f64) {
        if let Some(Item::Tab(index)) = self.item_at(point) {
            self.close(index);
        }
    }

    fn close(&self, index: usize) {
        let tab = Item::Tab(index);
        // Without the pointer it is VoiceOver, and the tabs of a column always measure the same. After the last tab there is none to bring, and the others may take its room.
        if !self.is_column()
            && !self.ivars().shown.borrow().is_pinned(index)
            && self.ivars().hovered.get().is_some()
        {
            let layout = self.layout_now();
            let is_last = layout.placed.last().is_some_and(|one| one.item == tab);
            let len = layout.find(tab).map(|one| one.len);
            self.ivars().held.set(len.filter(|_| !is_last));
        }
        self.run(Command::CloseTab(index));
    }

    /// What is in the lane, where a person sees it: each item, and the close button of a tab that shows it.
    pub fn frames(&self) -> Vec<(Item, NSRect, Option<NSRect>)> {
        let layout = self.layout_now();
        let seen = |mut frame: NSRect| {
            *self.start_of(&mut frame) -= self.scroll();
            frame
        };
        let frames = layout.placed.iter().map(|one| {
            let frame = self.frame_of(one);
            let cell = self.cell_of(one.item);
            let close = cell
                .and_then(|cell| cell.close_button())
                .map(|(mut close, _)| {
                    close.origin.x += frame.origin.x;
                    close.origin.y += frame.origin.y;
                    close
                });
            (one.item, seen(frame), close.map(seen))
        });
        frames.collect()
    }

    pub fn plus_frame(&self) -> NSRect {
        let start = self.layout_now().plus;
        if self.is_column() {
            self.across(start, column().plus, SIDE, self.width_from(SIDE))
        } else {
            self.across(start, PLUS, TOP, TAB)
        }
    }

    pub fn is_column(&self) -> bool {
        self.ivars().is_column.get()
    }

    /// Turns the strip. Its owner puts it somewhere else.
    pub fn set_column(&self, is_column: bool) {
        if self.ivars().is_column.replace(is_column) == is_column {
            return;
        }
        self.forget_press();
        self.ivars().held.take();
        self.ivars().scroll.set(0.0);
        if !is_column {
            self.setFrameSize(NSSize::new(self.frame().size.width, HEIGHT));
        }
        self.fit();
    }

    fn measures(&self) -> Measures {
        if self.is_column() {
            return column();
        }
        let (least, most) = ROW.tab;
        let most = self.ivars().held.get().unwrap_or(most);
        Measures {
            tab: (least, most),
            ..ROW
        }
    }

    /// What is at `start` along the strip, and at `side` from its edge.
    fn across(&self, start: f64, len: f64, side: f64, height: f64) -> NSRect {
        if self.is_column() {
            NSRect::new(NSPoint::new(side, start), NSSize::new(height, len))
        } else {
            NSRect::new(NSPoint::new(start, side), NSSize::new(len, height))
        }
    }

    fn start_of<'a>(&self, frame: &'a mut NSRect) -> &'a mut f64 {
        if self.is_column() {
            &mut frame.origin.y
        } else {
            &mut frame.origin.x
        }
    }

    /// What is left of the width of a column.
    fn width_from(&self, left: f64) -> f64 {
        (self.bounds().size.width - left - SIDE).max(0.0)
    }

    /// `None` when the popover of a group is not open.
    pub fn edited_name(&self) -> Option<String> {
        self.ivars().editor.get()?.name()
    }

    /// How many pictures of it the screen got.
    pub fn painted(&self) -> usize {
        self.ivars().picture.canvas.painted()
    }

    /// Red, green, blue and opacity of what is painted there.
    pub fn color_at(&self, point: NSPoint) -> Option<[u8; 4]> {
        self.ivars().picture.canvas.color_at(point)
    }

    pub fn shown(&self) -> Shown {
        self.ivars().shown.borrow().clone()
    }

    pub fn layout_now(&self) -> Layout {
        self.ivars().layout.borrow().clone()
    }

    pub fn scroll(&self) -> f64 {
        self.ivars().scroll.get()
    }

    /// Where an event is, along the strip.
    fn along(&self, event: &NSEvent) -> f64 {
        self.along_point(self.convertPoint_fromView(event.locationInWindow(), None))
    }

    pub fn along_point(&self, point: NSPoint) -> f64 {
        if self.is_column() { point.y } else { point.x }
    }

    pub fn item_at(&self, point: f64) -> Option<Item> {
        let layout = self.ivars().layout.borrow();
        layout.at(point, self.scroll()).map(|one| one.item)
    }

    fn hover(&self, item: Option<Item>) {
        if self.ivars().hovered.replace(item) != item {
            self.place(false);
        }
    }

    /// How an item looks now.
    fn face(&self, shown: &Shown, item: Item) -> Face {
        let hovered = self.ivars().hovered.get();
        let (lifted, pressed) = (self.lifted(), self.pressed());
        let touch = Touch {
            hovered: hovered == Some(item) && lifted.is_none(),
            pressed: pressed == Some(item),
            focused: self.cell_of(item).is_some_and(|cell| cell.has_keyboard()),
        };
        let is_lifted = match (item, lifted) {
            (Item::Tab(index), Some(Item::Chip(id))) => shown.own[index] == Some(id),
            _ => lifted == Some(item),
        };
        match item {
            Item::Tab(index) => Face {
                text: shown.tabs[index].text.clone().into(),
                color: None,
                pinned: shown.is_pinned(index),
                active: index == shown.active,
                asleep: shown.tabs[index].asleep,
                asks: shown.tabs[index].asks,
                private: shown.tabs[index].private,
                mark: shown.tabs[index].mark.clone(),
                sound: shown.tabs[index].sound,
                loading: shown.tabs[index].loading,
                touch,
                lifted: is_lifted,
                close: None,
            },
            Item::Chip(id) => Face {
                text: shown.chip_text(id).into(),
                color: shown.group(id).map(|group| group.look.color),
                touch,
                lifted: is_lifted,
                asks: shown.hides_question(id),
                ..Face::default()
            },
        }
    }

    fn fit(&self) {
        let front = Item::Tab(self.ivars().shown.borrow().active);
        self.measure();
        self.aim(front);
        self.place(false);
    }

    fn measure(&self) {
        let iv = self.ivars();
        let shown = iv.shown.borrow();
        let chips = shown.groups.iter().map(|group| Chip {
            id: group.id,
            len: if self.is_column() {
                COLUMN_TAB
            } else {
                chip_size(&shown.chip_text(group.id), CHIP).width
            },
            collapsed: group.look.collapsed,
        });
        let chips: Vec<_> = chips.collect();
        let size = self.bounds().size;
        let room = self.along_point(NSPoint::new(size.width, size.height));
        let private = |(index, title): (usize, &Title)| title.private.then_some(index);
        let mut layout = Layout::new(&shown.own, &chips, shown.pinned, room, self.measures());
        layout.loners = shown.tabs.iter().enumerate().filter_map(private).collect();
        iv.layout.replace(layout);
    }

    /// Changes the scroll so that an item can be seen, without showing it yet.
    fn aim(&self, item: Item) {
        let scroll = self.ivars().layout.borrow().scroll_to(item, self.scroll());
        self.ivars().scroll.set(scroll);
    }

    fn limit_scroll(&self) {
        let furthest = self.ivars().layout.borrow().furthest_scroll();
        let scroll = self.scroll().clamp(0.0, furthest);
        self.ivars().scroll.set(scroll);
    }

    fn scroll_to(&self, item: Item) {
        self.aim(item);
        self.place(false);
    }

    /// Returns false when there is nothing more to see there.
    pub fn scroll_by(&self, points: f64) -> bool {
        let before = self.scroll();
        self.ivars().scroll.set(before + points);
        self.limit_scroll();
        let has_moved = self.scroll() != before;
        if has_moved {
            self.place(false);
        }
        has_moved
    }

    /// Puts everything where it goes. What a person drags is where the pointer is.
    pub fn place(&self, animated: bool) {
        let iv = self.ivars();
        let layout = self.layout_now();
        let drag = iv.press.borrow().as_ref().and_then(Press::drag);
        let lifted = self.lifted();
        let placed = drag.as_ref().map_or(&layout.placed, |drag| &drag.placed);
        // How far the ones that move are from the place that waits for them.
        let away = |group: Option<GroupId>, item: Option<Item>| {
            let is_moved = match lifted {
                Some(Item::Chip(id)) => group == Some(id),
                Some(tab) => item == Some(tab),
                None => false,
            };
            let own = lifted.and_then(|item| placed.iter().find(|one| one.item == item));
            let start = drag.as_ref().map(|drag| drag.start);
            let away = start.zip(own).map(|(start, own)| start - own.start);
            away.filter(|_| is_moved)
        };

        let gap = self.measures().gap;
        let size = self.bounds().size;
        let thick = if self.is_column() {
            size.width
        } else {
            size.height
        };
        let len = match drag {
            Some(_) => layout.seen,
            None => layout.seen.min(layout.end + gap),
        };
        let lane = self.across(0.0, len, 0.0, thick);
        let scroll = self.across(self.scroll(), 0.0, 0.0, 0.0);
        iv.lane.setFrameSize(lane.size);
        iv.lane.setBoundsOrigin(scroll.origin);
        let plus = self.plus_frame();
        if let Some(button) = iv.plus.get() {
            button.setFrame(plus);
        }
        let start = layout.plus + self.measures().plus + gap;
        let all = self.along_point(NSPoint::new(size.width, size.height));
        iv.free
            .setFrame(self.across(start, (all - start).max(0.0), 0.0, thick));

        let shown = iv.shown.borrow();
        let mut things = Vec::new();
        for (key, cell) in self.cells() {
            let item = shown.item(key);
            let Some(one) = placed.iter().find(|one| Some(one.item) == item) else {
                cell.setHidden(true);
                continue;
            };
            let away = away(one.group, item);
            let mut frame = self.frame_of(one);
            *self.start_of(&mut frame) += away.unwrap_or_default();
            cell.setFrame(frame);
            cell.setHidden(false);
            let mut face = self.face(&shown, one.item);
            cell.set_state(
                face.active,
                !face.pinned && (face.active || face.touch.hovered),
            );
            face.close = cell
                .close_button()
                .map(|(frame, touch)| (frame.into(), touch));
            things.push(Thing {
                key,
                place: frame.into(),
                face,
                is_held: away.is_some(),
            });
        }
        things.sort_by_key(|thing| thing.face.lifted);
        let separators = if drag.is_none() {
            placed
                .windows(2)
                .filter_map(|pair| {
                    let (before, after) = (&pair[0], &pair[1]);
                    let (Item::Tab(a), Item::Tab(b)) = (before.item, after.item) else {
                        return None;
                    };
                    if shown.is_pinned(a) || shown.is_pinned(b) {
                        return None;
                    }
                    let middle = (before.end() + after.start) / 2.0;
                    let across = if self.is_column() {
                        let indent = before.group.or(after.group).map_or(0.0, |_| INDENT);
                        (thick + indent) / 2.0
                    } else {
                        TOP + TAB / 2.0
                    };
                    Some(
                        self.across(middle - 0.5, 1.0, across - SEPARATOR / 2.0, SEPARATOR)
                            .into(),
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let lines = lines(placed, !self.is_column())
            .into_iter()
            .filter_map(|(id, start, end)| {
                let away = away(Some(id), None);
                let side = if self.is_column() {
                    SIDE + 3.0
                } else {
                    TOP + TAB + 2.0
                };
                let start = start + away.unwrap_or_default();
                Some(Line {
                    group: id,
                    place: self.across(start, end - start, side, LINE).into(),
                    color: shown.group(id)?.look.color,
                    is_held: away.is_some(),
                })
            });
        let touch = iv.plus.get().map(|plus| plus.touch());
        let text = self.is_column().then(|| t!("common.new_tab").into());
        let look = Look {
            lane: lane.into(),
            scroll: scroll.into(),
            things,
            separators,
            lines: lines.collect(),
            plus: Plus {
                place: plus.into(),
                touch: touch.unwrap_or_default(),
                text,
            },
            colors: iv.colors.get(),
        };
        let is_still = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        self.place_grid(is_still);
        self.paint(look, animated && !is_still, len.max(start));
    }

    fn place_grid(&self, still: bool) {
        let iv = self.ivars();
        iv.grid
            .borrow_mut()
            .place(&iv.free, self.is_column(), iv.colors.get().dark, still);
    }

    fn refresh_grid(&self) {
        self.place_grid(NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion());
    }

    /// The picture is only as long as what it has, because each point of it is memory.
    fn paint(&self, look: Look, is_animated: bool, len: f64) {
        let Painted { canvas, .. } = &self.ivars().picture;
        let is_moving = self.ivars().picture.change(|picture| {
            picture.show(look, is_animated);
            picture.is_moving()
        });
        let size = self.bounds().size;
        let old = canvas.frame().size;
        let old = self.along_point(NSPoint::new(old.width, old.height));
        let len = if is_moving { len.max(old) } else { len };
        let new = if self.is_column() {
            NSSize::new(size.width, len.min(size.height))
        } else {
            NSSize::new(len.min(size.width), size.height)
        };
        canvas.setFrameSize(new);
    }

    /// In the lane.
    fn frame_of(&self, one: &Placed) -> NSRect {
        let chip = match one.item {
            Item::Tab(index) => {
                if self.is_column() && self.ivars().shown.borrow().is_pinned(index) {
                    return self.across(one.start, one.len, SIDE, one.len);
                }
                None
            }
            Item::Chip(id) => {
                let text = self.ivars().shown.borrow().chip_text(id);
                Some(chip_size(&text, CHIP))
            }
        };
        match (self.is_column(), chip) {
            (false, None) => self.across(one.start, one.len, TOP, TAB),
            (false, Some(chip)) => {
                let side = TOP + (TAB - chip.height) / 2.0;
                self.across(one.start, one.len, side, chip.height)
            }
            (true, None) => {
                let left = one.group.map_or(SIDE, |_| SIDE + INDENT);
                self.across(one.start, one.len, left, self.width_from(left))
            }
            (true, Some(chip)) => {
                let top = one.start + (one.len - chip.height) / 2.0;
                let width = chip.width.min(self.width_from(SIDE));
                self.across(top, chip.height, SIDE, width)
            }
        }
    }
}

fn colors(look: &NSAppearance) -> Colors {
    Colors {
        dark: theme::is_dark(look),
        sight: theme::sight(),
    }
}

impl Shown {
    fn is_pinned(&self, index: usize) -> bool {
        index < self.pinned
    }

    fn front(&self) -> Option<usize> {
        self.tabs.get(self.active).map(|title| title.key)
    }

    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.iter().find(|group| group.id == id)
    }

    pub fn count(&self, id: GroupId) -> usize {
        self.own.iter().filter(|own| **own == Some(id)).count()
    }

    fn has_the_order_of(&self, other: &Self) -> bool {
        let is_collapsed = |shown: &Self| {
            let groups = shown.groups.iter();
            groups.map(|g| g.look.collapsed).collect::<Vec<_>>()
        };
        let keys = |shown: &Self| shown.tabs.iter().map(|t| t.key).collect::<Vec<_>>();
        self.pinned == other.pinned
            && self.own == other.own
            && keys(self) == keys(other)
            && is_collapsed(self) == is_collapsed(other)
    }

    fn key(&self, item: Item) -> Option<Key> {
        match item {
            Item::Tab(index) => self.tabs.get(index).map(|title| Key::Tab(title.key)),
            Item::Chip(id) => Some(Key::Chip(id)),
        }
    }

    fn item(&self, key: Key) -> Option<Item> {
        match key {
            Key::Tab(key) => {
                let index = self.tabs.iter().position(|title| title.key == key);
                index.map(Item::Tab)
            }
            Key::Chip(id) => self.group(id).map(|_| Item::Chip(id)),
        }
    }

    /// The chips and the tabs as a person finds them.
    fn order(&self) -> Vec<Key> {
        let mut order = Vec::new();
        for (index, title) in self.tabs.iter().enumerate() {
            let own = self.own[index];
            if let Some(id) = own
                && (index == 0 || self.own[index - 1] != own)
            {
                order.push(Key::Chip(id));
            }
            let is_hidden = own.and_then(|id| self.group(id));
            if is_hidden.is_none_or(|group| !group.look.collapsed) {
                order.push(Key::Tab(title.key));
            }
        }
        order
    }

    /// The name, and how many tabs there are when nobody can see them.
    pub fn chip_text(&self, id: GroupId) -> String {
        let Some(group) = self.group(id) else {
            return String::new();
        };
        let name = group.look.name.trim();
        let count = self.count(id);
        match (group.look.collapsed, name) {
            (false, name) => name.into(),
            (true, "") => count.to_string(),
            (true, name) => format!("{name} · {count}"),
        }
    }

    /// Whether one of its tabs has a question and nobody can see that tab.
    fn hides_question(&self, id: GroupId) -> bool {
        let is_hidden = self.group(id).is_some_and(|group| group.look.collapsed);
        let mut own = self.tabs.iter().zip(&self.own);
        is_hidden && own.any(|(tab, own)| *own == Some(id) && tab.asks)
    }

    /// What VoiceOver says of a cell, and what the pointer does.
    fn explain(&self, key: Key) -> (String, String) {
        match self.item(key) {
            Some(Item::Tab(index)) => {
                let title = &self.tabs[index];
                let notes = [
                    self.is_pinned(index).then(|| t!("strip.pinned")),
                    title.private.then(|| t!("strip.private")),
                    title.asleep.then(|| t!("strip.asleep")),
                    title.asks.then(|| t!("strip.asks")),
                    (title.sound == Sound::Playing).then(|| t!("strip.playing")),
                    (title.sound == Sound::Muted).then(|| t!("strip.muted")),
                ];
                let mut help = title.text.clone();
                for note in notes.iter().flatten() {
                    help += " ";
                    help += note;
                }
                let group = self.own[index].and_then(|id| self.group(id));
                let group = group.map(|group| format!(", {}", called(group)));
                (format!("{help}{}", group.unwrap_or_default()), help)
            }
            Some(Item::Chip(id)) => {
                let group = self.group(id).expect("the item exists");
                let is_hidden = group.look.collapsed;
                let mut label = vec![called(group).into(), many!("strip.tabs", self.count(id))];
                label.push(if is_hidden {
                    t!("strip.hidden").into()
                } else {
                    t!("strip.in_sight").into()
                });
                if self.hides_question(id) {
                    label.push(t!("strip.with_question").into());
                }
                let help = match (group.look.name.trim(), is_hidden) {
                    ("", true) => t!("strip.show_unnamed"),
                    ("", false) => t!("strip.hide_unnamed"),
                    (name, true) => t!("strip.show_group", name = name),
                    (name, false) => t!("strip.hide_group", name = name),
                };
                (label.join(", "), help.into())
            }
            None => Default::default(),
        }
    }
}

fn called(group: &Group) -> Cow<'static, str> {
    match group.look.name.trim() {
        "" => t!("strip.unnamed"),
        name => t!("strip.group", name = name),
    }
}
