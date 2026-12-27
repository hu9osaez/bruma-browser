//! A list of cards that only has the rows in sight, so it can be as long as it needs. Whoever has it says what each row is.
//!
//! What a person does goes to its target as an action: `pressRow:`, `openSelected:`, `openInNewTabs:`, `removeSelected:`,
//! and `listAppeared:` when its tab comes to the front.

use std::cell::Cell;
use std::ptr;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, Bool, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use super::button::HandButton;
use super::chosen::Inverted;
use super::layout::{self, MARGIN, WIDTH, activate, center};
use super::theme;

pub const TITLE_HEIGHT: f64 = 44.0;
const RADIUS: f64 = 12.0;
const TITLE: &str = "title";
const ROW: &str = "row";

/// Where a row is in its card.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Edge {
    /// The name of a group is in no card.
    #[default]
    Outside,
    Alone,
    First,
    Middle,
    Last,
}

impl Edge {
    /// For a row in a card. Says whether the card goes on before it and after it.
    pub fn between(before: bool, after: bool) -> Self {
        match (before, after) {
            (false, false) => Self::Alone,
            (false, true) => Self::First,
            (true, true) => Self::Middle,
            (true, false) => Self::Last,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    pub row: usize,
    /// With Command, or with the button in the middle.
    pub behind: bool,
}

#[derive(Default)]
pub struct ListIvars {
    /// Where the button of the mouse went down.
    held: Cell<Option<usize>>,
    pressed: Cell<Option<Press>>,
    hovered: Cell<Option<usize>>,
}

define_class!(
    // SAFETY: NSTableView has no subclassing requirements, and `List` does not implement `Drop`.
    #[unsafe(super(NSTableView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ListIvars]
    pub struct List;

    unsafe impl NSObjectProtocol for List {}

    impl List {
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            match action_of(event) {
                Some(action) => self.act(action),
                None => unsafe { msg_send![super(self), keyDown: event] },
            }
        }

        /// The keys with Command come here and not as the others.
        #[unsafe(method(performKeyEquivalent:))]
        fn key_equivalent(&self, event: &NSEvent) -> Bool {
            let focus = self.window().and_then(|window| window.firstResponder());
            let has_focus = focus.is_some_and(|focus| ptr::addr_eq(&*focus, self));
            if has_focus && action_of(event) == Some(sel!(openInNewTabs:)) {
                self.act(sel!(openInNewTabs:));
                return Bool::YES;
            }
            unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }

        /// A press opens the row, as a link does. With Shift it chooses, as in any other list.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if event.modifierFlags().contains(NSEventModifierFlags::Shift) {
                return unsafe { msg_send![super(self), mouseDown: event] };
            }
            if let Some(window) = self.window() {
                window.makeFirstResponder(Some(self));
            }
            self.ivars().held.set(self.row_under(event));
        }

        /// With more or fewer rows, the one under a button that is down can be another one.
        #[unsafe(method(reloadData))]
        fn reload(&self) {
            let before = self.numberOfRows();
            let _: () = unsafe { msg_send![super(self), reloadData] };
            if self.numberOfRows() != before {
                self.ivars().held.take();
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let has_command = event.modifierFlags().contains(NSEventModifierFlags::Command);
            self.release(event, has_command);
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            self.ivars().held.set(self.row_under(event));
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            self.release(event, true);
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            let _: () = unsafe { msg_send![super(self), updateTrackingAreas] };
            let own = |area: &NSTrackingArea| area.owner().is_some_and(|owner| ptr::addr_eq(&*owner, self));
            if self.trackingAreas().iter().any(|area| own(&area) && area.options().contains(NSTrackingAreaOptions::MouseMoved)) {
                return;
            }
            let options = NSTrackingAreaOptions::MouseMoved
                | NSTrackingAreaOptions::MouseEnteredAndExited
                | NSTrackingAreaOptions::ActiveInKeyWindow
                | NSTrackingAreaOptions::InVisibleRect;
            // SAFETY: the owner implements the methods of the mouse, and the area goes away with it.
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    <NSTrackingArea as objc2::AnyThread>::alloc(),
                    NSRect::ZERO,
                    options,
                    Some(self),
                    None,
                )
            };
            self.addTrackingArea(&area);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.hover(self.row_under(event));
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.hover(None);
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn moved_to_window(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidMoveToWindow] };
            if self.window().is_some() {
                self.act(sel!(listAppeared:));
            }
        }
    }
);

impl List {
    /// `name` is what VoiceOver calls it.
    pub fn new(name: &str, mtm: MainThreadMarker) -> Retained<Self> {
        let new: Allocated<Self> = Self::alloc(mtm);
        let new = new.set_ivars(ListIvars::default());
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(new), initWithFrame: NSRect::ZERO] };
        let name = NSString::from_str(name);
        let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &name);
        column.setTitle(&name);
        this.addTableColumn(&column);
        this.setHeaderView(None);
        this.setStyle(NSTableViewStyle::Plain);
        this.setColumnAutoresizingStyle(
            NSTableViewColumnAutoresizingStyle::LastColumnOnlyAutoresizingStyle,
        );
        this.setIntercellSpacing(NSSize::ZERO);
        this.setBackgroundColor(&NSColor::clearColor());
        this.setFocusRingType(NSFocusRingType::None);
        this.setAccessibilityLabel(Some(&name));
        this
    }

    /// `target` implements the actions that it wants, and lives as long as the list is in the window.
    pub fn connect(
        &self,
        source: &ProtocolObject<dyn NSTableViewDataSource>,
        delegate: &ProtocolObject<dyn NSTableViewDelegate>,
        target: &AnyObject,
    ) {
        // SAFETY: the table does not keep any of them, and forgets them when they go away.
        unsafe {
            self.setDataSource(Some(source));
            self.setDelegate(Some(delegate));
            self.setTarget(Some(target));
        }
    }

    /// `scroll` is what scrolls it. `owner` hears of it with `scrolled:`.
    pub fn put_in(&self, scroll: &NSScrollView, owner: &AnyObject) {
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDrawsBackground(false);
        scroll.setAutomaticallyAdjustsContentInsets(false);
        scroll.setContentInsets(NSEdgeInsets {
            top: 0.0,
            left: 0.0,
            bottom: MARGIN,
            right: 0.0,
        });
        scroll.setDocumentView(Some(self));
        let clip = scroll.contentView();
        clip.setPostsBoundsChangedNotifications(true);
        // SAFETY: `owner` implements the method, and the center forgets it when it goes away.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                owner,
                sel!(scrolled:),
                Some(NSViewBoundsDidChangeNotification),
                Some(&clip),
            );
        }
    }

    /// What `pressRow:` is about.
    pub fn pressed(&self) -> Option<Press> {
        self.ivars().pressed.get()
    }

    pub fn row_of(&self, control: &NSView) -> Option<usize> {
        self.rowForView(control).try_into().ok()
    }

    pub fn row_view(&self, row: usize) -> Option<Retained<ListRow>> {
        let view = self.rowViewAtRow_makeIfNecessary(row as NSInteger, false)?;
        view.downcast().ok()
    }

    /// The view that `row` has in the only column, when it is in sight.
    pub fn cell(&self, row: usize) -> Option<Retained<ListCell>> {
        let view = self.viewAtColumn_row_makeIfNecessary(0, row as NSInteger, false)?;
        view.downcast().ok()
    }

    pub fn rows_in_sight(&self) -> std::ops::Range<usize> {
        let seen = self.rowsInRect(self.visibleRect());
        seen.location..seen.location + seen.length
    }

    /// The middle of `row` in `ground`, from the top.
    pub fn middle_of(&self, row: usize, ground: &NSView) -> [f64; 2] {
        let rect = self.rectOfRow(row as NSInteger);
        let middle = NSPoint::new(
            rect.origin.x + rect.size.width / 2.0,
            rect.origin.y + rect.size.height / 2.0,
        );
        let middle = ground.convertPoint_fromView(middle, Some(self));
        [middle.x, ground.bounds().size.height - middle.y]
    }

    pub fn select(&self, row: usize) {
        let only = NSIndexSet::indexSetWithIndex(row);
        self.selectRowIndexes_byExtendingSelection(&only, false);
        self.scrollRowToVisible(row as NSInteger);
    }

    /// For a control in a row that chooses it, or not any more.
    pub fn toggle(&self, row: usize) {
        if self.isRowSelected(row as NSInteger) {
            self.deselectRow(row as NSInteger);
        } else {
            let one = NSIndexSet::indexSetWithIndex(row);
            self.selectRowIndexes_byExtendingSelection(&one, true);
        }
    }

    /// The rows move under a mouse that does not.
    pub fn hover_again(&self) {
        // Nobody was over it, and only the mouse can change that.
        if self.ivars().hovered.get().is_none() {
            return;
        }
        let point = self
            .window()
            .map(|window| window.mouseLocationOutsideOfEventStream());
        self.hover(point.and_then(|point| self.row_at(point)));
    }

    fn hover(&self, row: Option<usize>) {
        let last = self.ivars().hovered.replace(row);
        if last == row {
            return;
        }
        for (row, is_over) in [(last, false), (row, true)] {
            if let Some(view) = row.and_then(|row| self.row_view(row)) {
                view.set_hovered(is_over);
            }
        }
    }

    fn release(&self, event: &NSEvent, behind: bool) {
        let held = self.ivars().held.take();
        // The page can go away with what it opens.
        let _this = self.retain();
        if let Some(row) = held.filter(|_| held == self.row_under(event)) {
            self.ivars().pressed.set(Some(Press { row, behind }));
            self.act(sel!(pressRow:));
            self.ivars().pressed.take();
        }
    }

    fn row_under(&self, event: &NSEvent) -> Option<usize> {
        self.row_at(event.locationInWindow())
    }

    fn row_at(&self, point: NSPoint) -> Option<usize> {
        let point = self.convertPoint_fromView(point, None);
        let is_in = self.mouse_inRect(point, self.visibleRect());
        let card = card_in(self.bounds());
        let is_in = is_in && (card.origin.x..card.origin.x + card.size.width).contains(&point.x);
        self.rowAtPoint(point).try_into().ok().filter(|_| is_in)
    }

    fn act(&self, action: Sel) {
        // SAFETY: AppKit asks the target whether it implements the action.
        unsafe { self.sendAction_to(Some(action), self.target().as_deref()) };
    }

    /// The view of a whole row, for the delegate.
    pub fn row(&self, row: usize, edge: Edge, opens: bool) -> Retained<ListRow> {
        let name = NSString::from_str(ROW);
        // SAFETY: only this function makes rows for the table.
        let used = unsafe { self.makeViewWithIdentifier_owner(&name, None) };
        let view = used
            .and_then(|view| view.downcast::<ListRow>().ok())
            .unwrap_or_else(|| {
                let new = ListRow::alloc(self.mtm()).set_ivars(RowIvars::default());
                // SAFETY: the signature of NSView's designated initializer.
                let new: Retained<ListRow> =
                    unsafe { msg_send![super(new), initWithFrame: NSRect::ZERO] };
                new.setIdentifier(Some(&name));
                new
            });
        view.ivars().opens.set(opens);
        view.set_hovered(self.ivars().hovered.get() == Some(row));
        view.set_edge(edge);
        view
    }

    pub fn title(&self, text: &str) -> Retained<ListCell> {
        let name = NSString::from_str(TITLE);
        let cell = self.used_cell(&name).unwrap_or_else(|| {
            let mtm = self.mtm();
            let label = layout::heading("", mtm);
            let cell = ListCell::new(
                Some(&name),
                Parts {
                    texts: vec![label.clone()],
                    ..Parts::default()
                },
                mtm,
            );
            label.setTranslatesAutoresizingMaskIntoConstraints(false);
            cell.addSubview(&label);
            center(&label, &cell);
            activate(&[label
                .bottomAnchor()
                .constraintEqualToAnchor_constant(&cell.bottomAnchor(), -8.0)]);
            cell
        });
        cell.parts().texts[0].setStringValue(&NSString::from_str(text));
        cell
    }

    pub fn used_cell(&self, name: &NSString) -> Option<Retained<ListCell>> {
        // SAFETY: only `ListCell::new` makes views with a name for the table.
        let used = unsafe { self.makeViewWithIdentifier_owner(name, None) };
        used.and_then(|view| view.downcast().ok())
    }
}

fn action_of(event: &NSEvent) -> Option<Sel> {
    let keys = event.charactersIgnoringModifiers()?.to_string();
    let has_command = event
        .modifierFlags()
        .contains(NSEventModifierFlags::Command);
    match keys.chars().next()? {
        '\r' | '\u{3}' if has_command => Some(sel!(openInNewTabs:)),
        '\r' | '\u{3}' => Some(sel!(openSelected:)),
        '\u{7f}' | '\u{f728}' => Some(sel!(removeSelected:)),
        _ => None,
    }
}

/// The part of a row that `layout::center` gives to what is in it.
fn card_in(row: NSRect) -> NSRect {
    let width = (row.size.width - 2.0 * MARGIN).clamp(0.0, WIDTH);
    let x = row.origin.x + (row.size.width - width) / 2.0;
    NSRect::new(
        NSPoint::new(x, row.origin.y),
        NSSize::new(width, row.size.height),
    )
}

#[derive(Default)]
pub struct RowIvars {
    edge: Cell<Edge>,
    /// Whether a press on it goes somewhere.
    opens: Cell<bool>,
    hovered: Cell<bool>,
}

define_class!(
    /// A part of a card.
    // SAFETY: NSTableRowView has no subclassing requirements, and `ListRow` does not implement `Drop`.
    #[unsafe(super(NSTableRowView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RowIvars]
    pub struct ListRow;

    unsafe impl NSObjectProtocol for ListRow {}

    impl ListRow {
        #[unsafe(method(drawBackgroundInRect:))]
        fn draw_background(&self, _dirty: NSRect) {
            self.draw_card();
        }

        #[unsafe(method(drawSelectionInRect:))]
        fn draw_selection(&self, _dirty: NSRect) {}

        /// The color of the selection is light, so the text stays as it is.
        #[unsafe(method(interiorBackgroundStyle))]
        fn style_of_text(&self) -> NSBackgroundStyle {
            NSBackgroundStyle::Normal
        }

        #[unsafe(method(setSelected:))]
        fn select(&self, selected: bool) {
            let _: () = unsafe { msg_send![super(self), setSelected: selected] };
            self.tell_cell();
        }

        #[unsafe(method(didAddSubview:))]
        fn added(&self, view: &NSView) {
            let _: () = unsafe { msg_send![super(self), didAddSubview: view] };
            self.tell_cell();
        }

        #[unsafe(method(resetCursorRects))]
        fn hand(&self) {
            if self.ivars().opens.get() {
                self.addCursorRect_cursor(card_in(self.bounds()), &NSCursor::pointingHandCursor());
            }
        }
    }
);

impl ListRow {
    pub fn set_edge(&self, edge: Edge) {
        self.ivars().edge.set(edge);
        NSView::setNeedsDisplay(self, true);
    }

    fn set_hovered(&self, is_over: bool) {
        if self.ivars().hovered.replace(is_over) != is_over {
            NSView::setNeedsDisplay(self, true);
            self.tell_cell();
        }
    }

    fn tell_cell(&self) {
        let is_over = self.ivars().hovered.get();
        for view in self.subviews() {
            if let Some(cell) = view.downcast_ref::<ListCell>() {
                cell.show(is_over, self.isSelected());
            }
        }
    }

    /// The same look as `layout::card`.
    fn draw_card(&self) {
        let edge = self.ivars().edge.get();
        if edge == Edge::Outside {
            return;
        }
        let row = self.bounds();
        let card = card_in(row);
        let (starts, ends) = (
            matches!(edge, Edge::Alone | Edge::First),
            matches!(edge, Edge::Alone | Edge::Last),
        );
        // What the other rows draw goes out of this one, and is cut.
        let above = if starts { 0.0 } else { 2.0 * RADIUS };
        let below = if ends { 0.0 } else { 2.0 * RADIUS };
        let all = NSRect::new(
            NSPoint::new(card.origin.x, card.origin.y - above),
            NSSize::new(card.size.width, card.size.height + above + below),
        );
        let shape = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(all, RADIUS, RADIUS);
        NSGraphicsContext::saveGraphicsState_class();
        NSBezierPath::clipRect(row);
        theme::color(theme::CARD).setFill();
        shape.fill();
        let over = if self.isSelected() {
            Some(theme::ACCENT)
        } else {
            self.ivars().hovered.get().then_some(theme::VEIL)
        };
        if let Some(over) = over {
            theme::color(over).setFill();
            shape.fill();
        }
        if theme::sight().more_contrast {
            let half = NSInsetRect(all, 0.5, 0.5);
            let rim = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(half, RADIUS, RADIUS);
            theme::color(theme::EDGE).setStroke();
            rim.stroke();
        }
        if !ends {
            theme::line().setFill();
            let y = row.origin.y + row.size.height - 1.0;
            NSBezierPath::fillRect(NSRect::new(
                NSPoint::new(card.origin.x + 1.0, y),
                NSSize::new(card.size.width - 2.0, 1.0),
            ));
        }
        NSGraphicsContext::restoreGraphicsState_class();
    }
}

/// What a row changes after it is made.
#[derive(Default)]
pub struct Parts {
    /// While the row is chosen.
    pub inverted: Inverted,
    pub texts: Vec<Retained<NSTextField>>,
    pub icon: Option<Retained<NSImageView>>,
    pub bar: Option<Retained<NSProgressIndicator>>,
    /// Says whether the row is chosen.
    pub check: Option<Retained<HandButton>>,
    /// Only seen in the row under the mouse. They are always there for VoiceOver.
    pub quiet: Vec<Retained<HandButton>>,
}

define_class!(
    // SAFETY: NSTableCellView has no subclassing requirements, and `ListCell` does not implement `Drop`.
    #[unsafe(super(NSTableCellView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Parts]
    pub struct ListCell;

    unsafe impl NSObjectProtocol for ListCell {}
);

impl ListCell {
    /// Whoever makes it puts the parts inside. One without a name is used once.
    pub fn new(name: Option<&NSString>, parts: Parts, mtm: MainThreadMarker) -> Retained<Self> {
        let new = Self::alloc(mtm).set_ivars(parts);
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(new), initWithFrame: NSRect::ZERO] };
        this.setIdentifier(name);
        this.show(false, false);
        this
    }

    /// Puts `row` in it, as wide as the card.
    pub fn hold(&self, row: &NSStackView) {
        row.setTranslatesAutoresizingMaskIntoConstraints(false);
        self.addSubview(row);
        center(row, self);
        activate(&[row
            .centerYAnchor()
            .constraintEqualToAnchor(&self.centerYAnchor())]);
    }

    pub fn parts(&self) -> &Parts {
        self.ivars()
    }

    fn show(&self, is_over: bool, is_selected: bool) {
        let opacity = |shown: bool| if shown { 1.0 } else { 0.0 };
        let parts = self.parts();
        parts.inverted.set(self, is_selected);
        for button in &parts.quiet {
            button.setAlphaValue(opacity(is_over));
        }
        if let Some(check) = &parts.check {
            check.setState(if is_selected {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_in_the_middle_and_leaves_a_margin() {
        let row = |width| NSRect::new(NSPoint::ZERO, NSSize::new(width, 30.0));
        for (width, x, wide) in [
            (1000.0, 120.0, 760.0),
            (500.0, 32.0, 436.0),
            (10.0, 5.0, 0.0),
        ] {
            let card = card_in(row(width));
            assert_eq!((card.origin.x, card.size.width), (x, wide), "{width}");
        }
    }
}
