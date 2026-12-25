//! What the address bar offers while somebody types: the end of a site, and a panel below with bookmarks and pages of the
//! history.
//!
//! The panel never gets the keyboard. The field keeps it, and what its keys do comes here first.

use std::cell::{Cell, OnceCell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::address::Address;
use bruma_core::history::{self, Completion};

use crate::browser::Browser;
use crate::browser::command::Command;

const MOST: usize = 6;
/// How many of them are for the history when both have something.
const VISITED: usize = 3;
const ROW_HEIGHT: f64 = 30.0;
/// Between the capsule and the panel.
const GAP: f64 = 6.0;
const MARGIN: f64 = 6.0;
const RADIUS: f64 = 14.0;

/// What `Browser` keeps for the address bar.
#[derive(Default)]
pub struct Suggestions {
    /// `None` while the panel is closed.
    typing: RefCell<Option<Typing>>,
    /// Whether the change of the text comes from here and not from a person.
    is_filling: Cell<bool>,
    panel: OnceCell<Retained<Panel>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suggested {
    pub address: String,
    pub title: String,
    /// Whether it is a bookmark.
    pub is_kept: bool,
}

impl Suggested {
    /// What to call it: a page can have no title.
    fn name(&self) -> &str {
        if self.title.is_empty() {
            &self.address
        } else {
            &self.title
        }
    }
}

/// The bookmarks and then the history, each address once. The history keeps some of the place.
fn mix(mut kept: Vec<Suggested>, visited: Vec<Suggested>) -> Vec<Suggested> {
    let is_in = |all: &[Suggested], one: &Suggested| all.iter().any(|a| a.address == one.address);
    let only_visited = visited.iter().filter(|one| !is_in(&kept, one)).count();
    kept.truncate(MOST - only_visited.min(VISITED));
    for one in visited {
        if !is_in(&kept, &one) {
            kept.push(one);
        }
    }
    kept.truncate(MOST);
    kept
}

struct Typing {
    text: String,
    /// What the field has selected after `text`.
    completion: Option<Completion>,
    pages: Vec<Suggested>,
    /// Position of the page that the field shows in the place of `text`.
    selected: Option<usize>,
}

impl Typing {
    /// What the field has while nothing else changes it.
    fn shown(&self) -> String {
        match (self.selected, &self.completion) {
            (Some(row), _) => self.pages[row].address.clone(),
            (None, Some(completion)) => format!("{}{}", self.text, completion.rest),
            (None, None) => self.text.clone(),
        }
    }

    /// Where Return goes, when it is not where the text of the field says.
    fn goal(&self) -> Option<String> {
        match self.selected {
            Some(row) => Some(self.pages[row].address.clone()),
            None => Some(self.completion.as_ref()?.address.clone()),
        }
    }

    /// Past each end of the pages is what the person typed.
    fn next(&self, is_down: bool) -> Option<usize> {
        if is_down {
            let next = self.selected.map_or(0, |row| row + 1);
            (next < self.pages.len()).then_some(next)
        } else {
            self.selected.unwrap_or(self.pages.len()).checked_sub(1)
        }
    }
}

impl Browser {
    /// For every change that a person makes in the address bar.
    pub fn address_typed(&self) {
        let suggestions = self.suggestions();
        let Some(editor) = self.address_editor() else {
            return;
        };
        // What an input method is putting together is not a text yet.
        if suggestions.is_filling.get() || NSTextInputClient::hasMarkedText(&*editor) {
            return;
        }
        let text = editor.string();
        let is_at_the_end =
            NSTextInputClient::selectedRange(&*editor) == NSRange::new(text.length(), 0);
        let end = text.length();
        let text = text.to_string();
        let (history, now) = (&self.visits().history, history::now());
        let pages = self.pages_like(&text, now);
        if pages.is_empty() {
            return self.close_suggestions();
        }
        // Somebody who deletes the end does not want it back, and a whole name may be a site that is new.
        let can_complete =
            is_at_the_end && self.address_field().has_grown() && !Address::is_host(&text);
        let completion = can_complete.then(|| history.complete(&text, now)).flatten();
        if let Some(completion) = &completion {
            self.fill_address(&editor, &completion.rest, NSRange::new(end, 0));
            let rest = NSString::from_str(&completion.rest).length();
            editor.setSelectedRange(NSRange::new(end, rest));
        }
        suggestions.typing.replace(Some(Typing {
            text,
            completion,
            pages,
            selected: None,
        }));
        self.suggestions_panel().show();
    }

    fn pages_like(&self, text: &str, now: i64) -> Vec<Suggested> {
        let tree = self.bookmarks().kept.now();
        let kept = tree.suggest(text, MOST).into_iter().map(|node| Suggested {
            address: node.address().unwrap_or_default().into(),
            title: node.name.clone(),
            is_kept: true,
        });
        let visited = self.visits().history.suggest(text, MOST, now).into_iter();
        let visited = visited.map(|page| Suggested {
            is_kept: tree.of_address(&page.address).is_some(),
            address: page.address,
            title: page.title,
        });
        mix(kept.collect(), visited.collect())
    }

    /// Returns whether the key was for the suggestions.
    pub fn press_in_suggestions(&self, editor: &NSTextView, action: Sel) -> bool {
        let Some(shown) = self.typing(|typing| typing.shown()) else {
            return false;
        };
        // Nobody says when Undo changes the text.
        if shown != editor.string().to_string() {
            self.close_suggestions();
            return false;
        }
        if action == sel!(insertNewline:) {
            let goal = self.typing(|typing| typing.goal()).flatten();
            let goal = goal.as_deref().and_then(Address::from_typed);
            let is_something = goal.is_some();
            if let Some(address) = goal {
                self.run_from_window(Command::Go(address));
            }
            return is_something;
        }
        let is_escape = action == sel!(cancelOperation:);
        let is_down = action == sel!(moveDown:);
        if !is_escape && !is_down && action != sel!(moveUp:) {
            return false;
        }
        let shown = self.typing(|typing| {
            typing.completion = None;
            typing.selected = if is_escape {
                None
            } else {
                typing.next(is_down)
            };
            typing.shown()
        });
        self.fill_address(
            editor,
            &shown.unwrap_or_default(),
            NSRange::new(0, editor.string().length()),
        );
        if is_escape {
            self.close_suggestions();
        } else {
            self.suggestions_panel().show_selected();
        }
        true
    }

    /// `None` while the panel is closed.
    fn typing<T>(&self, look: impl FnOnce(&mut Typing) -> T) -> Option<T> {
        self.suggestions().typing.borrow_mut().as_mut().map(look)
    }

    pub fn close_suggestions(&self) {
        if self.suggestions().typing.take().is_some() {
            self.suggestions_panel().close();
        }
    }

    /// The pages in the panel, and which one is selected.
    pub fn suggested_pages(&self) -> (Vec<Suggested>, Option<usize>) {
        self.typing(|typing| (typing.pages.clone(), typing.selected))
            .unwrap_or_default()
    }

    /// `None` when nobody is writing in the address bar.
    pub fn address_editor(&self) -> Option<Retained<NSTextView>> {
        self.address_field().currentEditor()?.downcast().ok()
    }

    /// As if somebody typed it, so that Undo keeps working.
    fn fill_address(&self, editor: &NSTextView, text: &str, place: NSRange) {
        let is_filling = &self.suggestions().is_filling;
        is_filling.set(true);
        // SAFETY: the method takes a string.
        unsafe { editor.insertText_replacementRange(&NSString::from_str(text), place) };
        is_filling.set(false);
    }

    fn suggestions_panel(&self) -> &Panel {
        let panel = &self.suggestions().panel;
        panel.get_or_init(|| Panel::new(self))
    }
}

pub struct Ivars {
    browser: Retained<Browser>,
    window: Retained<NSPanel>,
    table: Retained<List>,
}

define_class!(
    /// The first click on a window that is never the one in use has to count.
    // SAFETY: NSTableView has no subclassing requirements, and `List` does not implement `Drop`.
    #[unsafe(super(NSTableView))]
    #[thread_kind = MainThreadOnly]
    pub struct List;

    impl List {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }
    }
);

define_class!(
    /// AppKit would draw the selection square, and in gray because the field is what has the keyboard.
    // SAFETY: NSTableRowView has no subclassing requirements, and `Row` does not implement `Drop`.
    #[unsafe(super(NSTableRowView))]
    #[thread_kind = MainThreadOnly]
    pub struct Row;

    impl Row {
        #[unsafe(method(isEmphasized))]
        fn is_emphasized(&self) -> bool {
            true
        }

        #[unsafe(method(drawSelectionInRect:))]
        fn draw_selection(&self, _dirty: NSRect) {
            NSColor::selectedContentBackgroundColor().set();
            let radius = RADIUS - MARGIN;
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(self.bounds(), radius, radius).fill();
        }
    }
);

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Panel` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Panel;

    unsafe impl NSObjectProtocol for Panel {}

    unsafe impl NSControlTextEditingDelegate for Panel {}

    unsafe impl NSTableViewDataSource for Panel {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            self.ivars().browser.suggested_pages().0.len() as NSInteger
        }
    }

    unsafe impl NSTableViewDelegate for Panel {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view(&self, _table: &NSTableView, _column: Option<&NSTableColumn>, row: NSInteger) -> Option<Retained<NSView>> {
            let pages = self.ivars().browser.suggested_pages().0;
            pages.get(row as usize).map(|page| self.cell(page))
        }

        #[unsafe(method_id(tableView:rowViewForRow:))]
        fn row(&self, _table: &NSTableView, _row: NSInteger) -> Option<Retained<NSTableRowView>> {
            // SAFETY: the signature of NSView's designated initializer.
            let row: Retained<Row> = unsafe { msg_send![Row::alloc(self.mtm()), initWithFrame: NSRect::ZERO] };
            Some(Retained::into_super(row))
        }
    }

    impl Panel {
        #[unsafe(method(clicked:))]
        fn clicked(&self, table: &NSTableView) {
            let browser = &self.ivars().browser;
            let page = browser.suggested_pages().0.into_iter().nth(table.clickedRow() as usize);
            if let Some(page) = page {
                browser.open_visited(&page.address, false);
            }
        }
    }
);

impl Panel {
    fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        // SAFETY: `Ivars` owns the window, so closing it must not release it.
        let window = unsafe {
            let window = NSPanel::initWithContentRect_styleMask_backing_defer(
                NSPanel::alloc(mtm),
                NSRect::ZERO,
                NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(true);
        window.setHidesOnDeactivate(false);

        let back = NSVisualEffectView::new(mtm);
        back.setMaterial(NSVisualEffectMaterial::Menu);
        back.setState(NSVisualEffectState::Active);
        back.setMaskImage(Some(&rounded_mask()));
        window.setContentView(Some(&back));

        // SAFETY: the signature of NSView's designated initializer.
        let table: Retained<List> =
            unsafe { msg_send![List::alloc(mtm), initWithFrame: NSRect::ZERO] };
        let column =
            NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), ns_string!("page"));
        table.addTableColumn(&column);
        table.setHeaderView(None);
        table.setStyle(NSTableViewStyle::Plain);
        table.setBackgroundColor(&NSColor::clearColor());
        table.setRowHeight(ROW_HEIGHT);
        table.setIntercellSpacing(NSSize::ZERO);
        table.setRefusesFirstResponder(true);
        table.setAccessibilityLabel(Some(ns_string!("Sugerencias")));
        back.addSubview(&table);

        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            window,
            table,
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: `Panel` implements the action, and lives as long as the table.
        unsafe {
            let table = &this.ivars().table;
            table.setDataSource(Some(ProtocolObject::from_ref(&*this)));
            table.setDelegate(Some(ProtocolObject::from_ref(&*this)));
            table.setTarget(Some(&this));
            table.setAction(Some(sel!(clicked:)));
        }
        this
    }

    /// Below the address bar, with what there is to suggest now.
    fn show(&self) {
        let Ivars {
            browser,
            window,
            table,
        } = self.ivars();
        let bar = browser.address_field().capsule_on_screen();
        let rows = browser.suggested_pages().0.len() as f64;
        let size = NSSize::new(bar.size.width, rows * ROW_HEIGHT + 2.0 * MARGIN);
        let corner = NSPoint::new(bar.origin.x, bar.origin.y - GAP - size.height);
        window.setFrame_display(NSRect::new(corner, size), false);
        let width = size.width - 2.0 * MARGIN;
        for column in table.tableColumns() {
            column.setWidth(width);
        }
        table.setFrame(NSRect::new(
            NSPoint::new(MARGIN, MARGIN),
            NSSize::new(width, rows * ROW_HEIGHT),
        ));
        table.reloadData();
        window.invalidateShadow();
        if window.parentWindow().is_none() {
            // SAFETY: a panel that is in no other window.
            unsafe {
                browser
                    .window()
                    .addChildWindow_ordered(window, NSWindowOrderingMode::Above);
            }
        }
    }

    fn show_selected(&self) {
        let Ivars { browser, table, .. } = self.ivars();
        let (pages, selected) = browser.suggested_pages();
        let rows = selected.map_or_else(NSIndexSet::new, NSIndexSet::indexSetWithIndex);
        table.selectRowIndexes_byExtendingSelection(&rows, false);
        if let Some(row) = selected {
            let page = &pages[row];
            let kept = if page.is_kept { ", marcador" } else { "" };
            let text = format!("{}, {}{kept}", page.name(), short(&page.address));
            say(&text, browser.window());
        }
    }

    fn close(&self) {
        let Ivars {
            browser, window, ..
        } = self.ivars();
        browser.window().removeChildWindow(window);
        window.orderOut(None);
    }

    /// The title, and after it the address, which is what gives way. A bookmark has a star at the end.
    fn cell(&self, page: &Suggested) -> Retained<NSView> {
        let mtm = self.mtm();
        let label = |text: &str| {
            let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
            label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            label.setTranslatesAutoresizingMaskIntoConstraints(false);
            label
        };
        let (title, address) = (label(page.name()), label(short(&page.address)));
        address.setTextColor(Some(&NSColor::secondaryLabelColor()));
        address.setHidden(page.title.is_empty());
        let across = NSLayoutConstraintOrientation::Horizontal;
        title.setContentCompressionResistancePriority_forOrientation(400.0, across);
        address.setContentCompressionResistancePriority_forOrientation(300.0, across);
        title.setContentHuggingPriority_forOrientation(400.0, across);
        let cell = NSTableCellView::new(mtm);
        let mut end = -10.0;
        if page.is_kept {
            add_star(&cell);
            end = -32.0;
        }
        cell.addSubview(&title);
        cell.addSubview(&address);
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
            title
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&cell.leadingAnchor(), 10.0),
            title
                .centerYAnchor()
                .constraintEqualToAnchor(&cell.centerYAnchor()),
            title
                .widthAnchor()
                .constraintLessThanOrEqualToAnchor_multiplier(&cell.widthAnchor(), 0.65),
            address
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&title.trailingAnchor(), 10.0),
            address
                .firstBaselineAnchor()
                .constraintEqualToAnchor(&title.firstBaselineAnchor()),
            address
                .trailingAnchor()
                .constraintLessThanOrEqualToAnchor_constant(&cell.trailingAnchor(), end),
        ]));
        Retained::into_super(cell)
    }
}

fn add_star(cell: &NSTableCellView) {
    let (symbol, label) = (ns_string!("star.fill"), ns_string!("Marcador"));
    let Some(image) =
        NSImage::imageWithSystemSymbolName_accessibilityDescription(symbol, Some(label))
    else {
        return;
    };
    let star = NSImageView::imageViewWithImage(&image, cell.mtm());
    star.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    star.setTranslatesAutoresizingMaskIntoConstraints(false);
    cell.addSubview(&star);
    NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
        star.trailingAnchor()
            .constraintEqualToAnchor_constant(&cell.trailingAnchor(), -10.0),
        star.centerYAnchor()
            .constraintEqualToAnchor(&cell.centerYAnchor()),
        star.widthAnchor().constraintEqualToConstant(14.0),
    ]));
}

/// The address as people read it.
pub fn short(address: &str) -> &str {
    let rest = history::without_start(address);
    rest.strip_suffix('/').unwrap_or(rest)
}

/// VoiceOver follows the keyboard, which stays in the field.
pub fn say(text: &str, window: &NSWindow) {
    let text = NSString::from_str(text);
    // SAFETY: the keys and the notification are constants of AppKit, and the value of the key is a string.
    unsafe {
        let text: &AnyObject = &text;
        let info = NSDictionary::from_slices(&[NSAccessibilityAnnouncementKey], &[text]);
        NSAccessibilityPostNotificationWithUserInfo(
            window,
            NSAccessibilityAnnouncementRequestedNotification,
            Some(&info),
        );
    }
}

/// An image that stretches from its middle to any size.
pub fn rounded_mask() -> Retained<NSImage> {
    let side = 2.0 * RADIUS + 1.0;
    let size = NSSize::new(side, side);
    let draw = block2::RcBlock::new(|rect: NSRect| {
        NSColor::blackColor().set();
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, RADIUS, RADIUS).fill();
        true.into()
    });
    let mask = NSImage::imageWithSize_flipped_drawingHandler(size, false, &draw);
    mask.setCapInsets(NSEdgeInsets {
        top: RADIUS,
        left: RADIUS,
        bottom: RADIUS,
        right: RADIUS,
    });
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmarks_go_first_and_leave_room_for_the_history() {
        let all = |names: &str, is_kept| -> Vec<Suggested> {
            let one = |name: char| Suggested {
                address: name.into(),
                title: String::new(),
                is_kept,
            };
            names.chars().map(one).collect()
        };
        for (kept, visited, wanted) in [
            ("ab", "cd", "ABcd"),
            ("abcdef", "uvwxyz", "ABCuvw"),
            ("abcdef", "u", "ABCDEu"),
            ("abcdef", "", "ABCDEF"),
            ("a", "uvwxyz", "Auvwxy"),
            ("ab", "bcda", "ABcd"),
            ("abcdef", "fedcba", "ABCDEF"),
            ("", "ab", "ab"),
        ] {
            let mixed = mix(all(kept, true), all(visited, false)).into_iter();
            let mixed: String = mixed
                .map(|one| match one.is_kept {
                    true => one.address.to_uppercase(),
                    false => one.address,
                })
                .collect();
            assert_eq!(mixed, wanted, "{kept} and {visited}");
        }
    }
}
