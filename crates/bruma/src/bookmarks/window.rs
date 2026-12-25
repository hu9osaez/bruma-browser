//! The window with all the bookmarks, which only exists while it is open.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::bookmarks::{BAR, Kind, Mark, Node, OTHER};

use crate::bookmarks::menu::folder_image;
use crate::bookmarks::{Action, Behind};
use crate::browser::Browser;
use crate::browser::command::Command;
use crate::history::visits::command_is_down;

const SIZE: NSSize = NSSize::new(720.0, 520.0);
const MARGIN: f64 = 16.0;
const ROW_HEIGHT: f64 = 26.0;
/// Somebody may select everything and open it.
const MOST_TABS: usize = 20;

const NAME: &str = "name";
const ADDRESS: &str = "address";
/// What a drag inside of the window carries: the number of the bookmark.
const DRAGGED: &str = "app.bruma.bookmark";

pub struct Ivars {
    browser: Retained<Browser>,
    window: Retained<NSWindow>,
    search: Retained<NSSearchField>,
    outline: Retained<Outline>,
    scroll: Retained<NSScrollView>,
    remove: Retained<NSButton>,
    /// Takes the place of an empty list.
    nothing: Retained<NSTextField>,
    /// What the outline has for each bookmark. It does not keep them, and compares them by their place in memory.
    items: RefCell<HashMap<Mark, Retained<NSNumber>>>,
    /// The ones that the search found, in the place of the tree.
    found: RefCell<Option<Vec<Mark>>>,
    /// The folders that were open before the search, from the outside to the inside.
    open: RefCell<Vec<Mark>>,
}

define_class!(
    /// An outline where Return opens, Delete removes and Undo brings back.
    // SAFETY: NSOutlineView has no subclassing requirements, and `Outline` does not implement `Drop`.
    #[unsafe(super(NSOutlineView))]
    #[thread_kind = MainThreadOnly]
    struct Outline;

    impl Outline {
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            match action_of(event) {
                Some(action) => self.act(action),
                None => unsafe { msg_send![super(self), keyDown: event] },
            }
        }

        /// The keys with Command come here and not as the others.
        #[unsafe(method(performKeyEquivalent:))]
        fn key_equivalent(&self, event: &NSEvent) -> bool {
            let focus = self.window().and_then(|window| window.firstResponder());
            let has_focus = focus.is_some_and(|focus| ptr::addr_eq(&*focus, self));
            if has_focus && action_of(event) == Some(sel!(openInNewTabs:)) {
                self.act(sel!(openInNewTabs:));
                true
            } else {
                unsafe { msg_send![super(self), performKeyEquivalent: event] }
            }
        }

        #[unsafe(method(undo:))]
        fn undo(&self, _sender: Option<&AnyObject>) {
            self.act(sel!(restore:));
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, item: &NSMenuItem) -> bool {
            if item.action() == Some(sel!(undo:)) {
                self.owner().is_some_and(|owner| owner.browser().bookmarks().kept.can_restore())
            } else {
                self.validateUserInterfaceItem(ProtocolObject::from_ref(item))
            }
        }

        #[unsafe(method_id(menuForEvent:))]
        fn menu_for_event(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            let row = self.rowAtPoint(point);
            self.owner().and_then(|owner| owner.menu_at(row))
        }
    }
);

impl Outline {
    fn owner(&self) -> Option<Retained<BookmarkWindow>> {
        // SAFETY: the window with the bookmarks is the target while the outline lives.
        self.target()?.downcast().ok()
    }

    fn act(&self, action: Sel) {
        // SAFETY: the target implements what `action_of` gives, and `restore:`.
        unsafe { self.sendAction_to(Some(action), self.target().as_deref()) };
    }
}

fn action_of(event: &NSEvent) -> Option<Sel> {
    let keys = event.charactersIgnoringModifiers()?.to_string();
    match keys.chars().next()? {
        '\r' | '\u{3}' if command_is_down(event) => Some(sel!(openInNewTabs:)),
        '\r' | '\u{3}' => Some(sel!(openSelected:)),
        '\u{7f}' | '\u{f728}' => Some(sel!(removeSelected:)),
        _ => None,
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `BookmarkWindow` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct BookmarkWindow;

    unsafe impl NSObjectProtocol for BookmarkWindow {}

    unsafe impl NSWindowDelegate for BookmarkWindow {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            // Something of the window may still be in use here.
            // SAFETY: `BookmarkWindow` implements the method, and the run loop keeps it until then.
            unsafe { self.performSelector_withObject_afterDelay(sel!(letGo), None, 0.0) };
        }
    }

    unsafe impl NSControlTextEditingDelegate for BookmarkWindow {
        #[unsafe(method(controlTextDidChange:))]
        fn text_changed(&self, notification: &NSNotification) {
            if self.is_search(notification) {
                self.search();
            }
        }

        /// A name or an address that was changed in its place.
        #[unsafe(method(controlTextDidEndEditing:))]
        fn text_ended(&self, notification: &NSNotification) {
            let field = notification.object().and_then(|field| field.downcast::<NSTextField>().ok());
            if let Some(field) = field.filter(|_| !self.is_search(notification)) {
                self.keep(&field);
            }
        }

        /// From what was typed to the bookmarks that it found.
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn search_key(&self, control: &NSControl, _editor: &NSTextView, action: Sel) -> bool {
            let goes_down = ptr::addr_eq(control, &*self.ivars().search)
                && (action == sel!(moveDown:) || action == sel!(insertNewline:));
            if goes_down {
                self.select_row(0);
                self.window().makeFirstResponder(Some(&self.ivars().outline));
            }
            goes_down
        }
    }

    unsafe impl NSTextFieldDelegate for BookmarkWindow {}

    unsafe impl NSSearchFieldDelegate for BookmarkWindow {}

    unsafe impl NSOutlineViewDataSource for BookmarkWindow {
        #[unsafe(method(outlineView:numberOfChildrenOfItem:))]
        fn count(&self, _outline: &NSOutlineView, item: Option<&AnyObject>) -> NSInteger {
            self.inside(item, |inside| inside.len()) as NSInteger
        }

        #[unsafe(method_id(outlineView:child:ofItem:))]
        fn child(&self, _outline: &NSOutlineView, index: NSInteger, item: Option<&AnyObject>) -> Retained<AnyObject> {
            let id = self.inside(item, |inside| inside.get(index as usize).copied());
            self.item(id.unwrap_or(BAR)).into()
        }

        #[unsafe(method(outlineView:isItemExpandable:))]
        fn is_expandable(&self, _outline: &NSOutlineView, item: &AnyObject) -> bool {
            // A bookmark cannot be in the list twice.
            self.ivars().found.borrow().is_none() && self.is_folder(mark(item))
        }

        #[unsafe(method_id(outlineView:pasteboardWriterForItem:))]
        fn writer(&self, _outline: &NSOutlineView, item: &AnyObject) -> Option<Retained<ProtocolObject<dyn NSPasteboardWriting>>> {
            self.dragged(mark(item)).map(ProtocolObject::from_retained)
        }

        #[unsafe(method(outlineView:validateDrop:proposedItem:proposedChildIndex:))]
        fn validate_drop(&self, _outline: &NSOutlineView, info: &ProtocolObject<dyn NSDraggingInfo>, item: Option<&AnyObject>, _index: NSInteger) -> NSDragOperation {
            let ids = self.dropped(info);
            let can_move = item.is_some_and(|item| {
                self.ivars().found.borrow().is_none() && self.browser().bookmarks().kept.now().can_move(&ids, mark(item))
            });
            if can_move { NSDragOperation::Move } else { NSDragOperation::None }
        }

        #[unsafe(method(outlineView:acceptDrop:item:childIndex:))]
        fn accept_drop(&self, _outline: &NSOutlineView, info: &ProtocolObject<dyn NSDraggingInfo>, item: Option<&AnyObject>, index: NSInteger) -> bool {
            // On a folder and not between two bookmarks, it goes to the end.
            let index = usize::try_from(index).unwrap_or(usize::MAX);
            item.is_some_and(|item| self.drop_in(mark(item), index, &self.dropped(info)))
        }
    }

    unsafe impl NSOutlineViewDelegate for BookmarkWindow {
        #[unsafe(method_id(outlineView:viewForTableColumn:item:))]
        fn view(&self, outline: &NSOutlineView, column: Option<&NSTableColumn>, item: &AnyObject) -> Option<Retained<NSView>> {
            column.and_then(|column| self.cell(outline, column, mark(item))).map(Retained::into_super)
        }

        #[unsafe(method(outlineViewSelectionDidChange:))]
        fn selection_changed(&self, _notification: &NSNotification) {
            let can_remove = self.selected().iter().any(|id| ![BAR, OTHER].contains(id));
            self.ivars().remove.setEnabled(can_remove);
        }
    }

    impl BookmarkWindow {
        #[unsafe(method(letGo))]
        fn let_go(&self) {
            // Somebody may have opened it again.
            if !self.window().isVisible() {
                let own = &self.browser().bookmarks().window;
                let is_own = own.borrow().as_ref().is_some_and(|own| ptr::eq(&**own, self));
                if is_own && let Some(last) = own.take() {
                    let _ = Retained::autorelease_ptr(last);
                }
            }
        }

        /// Two clicks on a folder open it or close it, like the triangle.
        #[unsafe(method(doubleClicked:))]
        fn double_clicked(&self, outline: &NSOutlineView) {
            if outline.clickedRow() >= 0 {
                let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
                self.open(event.is_some_and(|event| command_is_down(&event)));
            }
        }

        #[unsafe(method(openSelected:))]
        fn open_selected(&self, _sender: &AnyObject) {
            self.open(false);
        }

        #[unsafe(method(openInNewTabs:))]
        fn open_in_new_tabs(&self, _sender: &AnyObject) {
            self.open(true);
        }

        #[unsafe(method(removeSelected:))]
        fn remove_selected(&self, _sender: &AnyObject) {
            let row = self.ivars().outline.selectedRowIndexes().firstIndex();
            let ids = self.selected();
            if ids.iter().any(|id| ![BAR, OTHER].contains(id)) {
                self.run(Action::Remove(ids));
                self.select_row(row);
            }
        }

        #[unsafe(method(restore:))]
        fn restore(&self, _sender: &AnyObject) {
            self.run(Action::Restore);
        }

        #[unsafe(method(editName:))]
        fn edit_name(&self, item: &NSMenuItem) {
            self.edit(Mark::from(item.tag() as u64), NAME);
        }

        #[unsafe(method(editAddress:))]
        fn edit_address(&self, item: &NSMenuItem) {
            self.edit(Mark::from(item.tag() as u64), ADDRESS);
        }

        /// In the folder that is selected, or in the one of what is selected.
        #[unsafe(method(newFolder:))]
        fn new_folder(&self, _sender: &AnyObject) {
            let iv = self.ivars();
            // What the search found has no place for it.
            iv.search.setStringValue(ns_string!(""));
            let id = self.selected().first().copied().unwrap_or(BAR);
            let folder = if self.is_folder(id) {
                id
            } else {
                let place = iv.browser.bookmarks().kept.now().place(id);
                place.map_or(BAR, |(folder, _)| folder)
            };
            self.search();
            match iv.browser.new_bookmark_folder("", folder) {
                Some(new) => self.edit(new, NAME),
                None => NSBeep(),
            }
        }
    }
);

impl BookmarkWindow {
    pub fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable;
        // SAFETY: `Ivars` owns the window, so closing it must not release it.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::ZERO, SIZE),
                style,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        window.setTitle(ns_string!("Marcadores"));
        window.setContentMinSize(NSSize::new(460.0, 260.0));
        window.setRestorable(false);
        window.center();

        // SAFETY: the signature of NSView's designated initializer.
        let outline: Retained<Outline> =
            unsafe { msg_send![Outline::alloc(mtm), initWithFrame: NSRect::ZERO] };
        let nothing =
            NSTextField::labelWithString(ns_string!("Ningún marcador tiene esas palabras."), mtm);
        nothing.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            window,
            search: NSSearchField::new(mtm),
            outline,
            scroll: NSScrollView::new(mtm),
            remove: NSButton::new(mtm),
            nothing,
            items: RefCell::default(),
            found: RefCell::default(),
            open: RefCell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.prepare_outline();
        this.fill_window();
        this
    }

    fn browser(&self) -> &Browser {
        &self.ivars().browser
    }

    pub fn window(&self) -> &NSWindow {
        &self.ivars().window
    }

    fn prepare_outline(&self) {
        let iv = self.ivars();
        let (outline, mtm) = (&iv.outline, self.mtm());
        for (name, title, width) in [(NAME, "Nombre", 380.0), (ADDRESS, "Dirección", 290.0)] {
            let name = NSString::from_str(name);
            let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &name);
            // Nobody sees it, but VoiceOver says it.
            column.setTitle(&NSString::from_str(title));
            column.setWidth(width);
            outline.addTableColumn(&column);
            if title == "Nombre" {
                // SAFETY: the outline has the column.
                unsafe { outline.setOutlineTableColumn(Some(&column)) };
            }
        }
        outline.setHeaderView(None);
        outline.setColumnAutoresizingStyle(
            NSTableViewColumnAutoresizingStyle::UniformColumnAutoresizingStyle,
        );
        outline.setRowHeight(ROW_HEIGHT);
        outline.setAllowsMultipleSelection(true);
        outline.setAutoresizesOutlineColumn(false);
        outline.setAccessibilityLabel(Some(ns_string!("Marcadores")));
        let dragged = NSString::from_str(DRAGGED);
        outline.registerForDraggedTypes(&NSArray::from_slice(&[&*dragged]));
        outline.setDraggingSourceOperationMask_forLocal(NSDragOperation::Move, true);
        outline.setDraggingSourceOperationMask_forLocal(NSDragOperation::Copy, false);
        // SAFETY: `BookmarkWindow` implements the actions, and lives as long as the outline.
        unsafe {
            outline.setDataSource(Some(ProtocolObject::from_ref(self)));
            outline.setDelegate(Some(ProtocolObject::from_ref(self)));
            outline.setTarget(Some(self));
            outline.setDoubleAction(Some(sel!(doubleClicked:)));
        }
        iv.scroll.setHasVerticalScroller(true);
        iv.scroll.setDocumentView(Some(outline));
    }

    fn fill_window(&self) {
        let iv = self.ivars();
        iv.window.setDelegate(Some(ProtocolObject::from_ref(self)));
        // SAFETY: `BookmarkWindow` outlives the field.
        unsafe { iv.search.setDelegate(Some(ProtocolObject::from_ref(self))) };
        let hint = ns_string!("Buscar por nombre o dirección");
        iv.search.setPlaceholderString(Some(hint));
        iv.search.setAccessibilityLabel(Some(hint));
        let new = NSButton::new(self.mtm());
        for (button, title, action) in [
            (&iv.remove, "Quitar", sel!(removeSelected:)),
            (&new, "Nueva carpeta", sel!(newFolder:)),
        ] {
            button.setTitle(&NSString::from_str(title));
            button.setBezelStyle(NSBezelStyle::Push);
            // SAFETY: `BookmarkWindow` implements both actions.
            unsafe {
                button.setTarget(Some(self));
                button.setAction(Some(action));
            }
        }
        iv.remove.setEnabled(false);
        let line = NSBox::new(self.mtm());
        line.setBoxType(NSBoxType::Separator);

        let content = iv
            .window
            .contentView()
            .expect("a window has a content view");
        let parts: [&NSView; 6] = [&iv.search, &iv.scroll, &iv.nothing, &line, &new, &iv.remove];
        for part in parts {
            part.setTranslatesAutoresizingMaskIntoConstraints(false);
            content.addSubview(part);
        }
        let (left, right) = (content.leadingAnchor(), content.trailingAnchor());
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
            iv.search
                .topAnchor()
                .constraintEqualToAnchor_constant(&content.topAnchor(), 12.0),
            iv.search
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&left, MARGIN),
            iv.search
                .trailingAnchor()
                .constraintEqualToAnchor_constant(&right, -MARGIN),
            iv.scroll
                .topAnchor()
                .constraintEqualToAnchor_constant(&iv.search.bottomAnchor(), 12.0),
            iv.scroll.leadingAnchor().constraintEqualToAnchor(&left),
            iv.scroll.trailingAnchor().constraintEqualToAnchor(&right),
            iv.nothing
                .centerXAnchor()
                .constraintEqualToAnchor(&iv.scroll.centerXAnchor()),
            iv.nothing
                .centerYAnchor()
                .constraintEqualToAnchor(&iv.scroll.centerYAnchor()),
            line.topAnchor()
                .constraintEqualToAnchor(&iv.scroll.bottomAnchor()),
            line.leadingAnchor().constraintEqualToAnchor(&left),
            line.trailingAnchor().constraintEqualToAnchor(&right),
            iv.remove
                .topAnchor()
                .constraintEqualToAnchor_constant(&line.bottomAnchor(), 12.0),
            iv.remove
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&left, MARGIN),
            new.centerYAnchor()
                .constraintEqualToAnchor(&iv.remove.centerYAnchor()),
            new.trailingAnchor()
                .constraintEqualToAnchor_constant(&right, -MARGIN),
            iv.remove
                .bottomAnchor()
                .constraintEqualToAnchor_constant(&content.bottomAnchor(), -12.0),
        ]));
        iv.window.setInitialFirstResponder(Some(&iv.search));
        // Tab goes through these. AppKit can find out on its own, but that takes as long as making the window.
        let stops: [&NSView; 4] = [&iv.search, &iv.outline, &iv.remove, &new];
        for (index, stop) in stops.iter().enumerate() {
            // SAFETY: all of them live as long as the window.
            unsafe { stop.setNextKeyView(Some(stops[(index + 1) % stops.len()])) };
        }
    }

    pub fn show(&self) {
        if !self.window().isVisible() {
            self.search();
            self.expand(&[BAR, OTHER]);
        }
        self.window().makeKeyAndOrderFront(None);
        self.window().makeFirstResponder(Some(&self.ivars().search));
    }

    /// The bookmarks are others now. What was selected or open stays so.
    pub fn refresh(&self) {
        let selected = self.selected();
        self.search();
        self.select(&selected);
    }

    fn search(&self) {
        let iv = self.ivars();
        let text = iv.search.stringValue().to_string();
        let found = (!text.trim().is_empty()).then(|| -> Vec<Mark> {
            let tree = iv.browser.bookmarks().kept.now();
            tree.find(&text).iter().map(|node| node.id).collect()
        });
        let found_nothing = found.as_ref().is_some_and(Vec::is_empty);
        let is_tree = found.is_none();
        let was_tree = iv.found.borrow().is_none();
        if was_tree && !is_tree {
            iv.open.replace(self.expanded());
        }
        iv.found.replace(found);
        iv.nothing.setHidden(!found_nothing);
        iv.outline.reloadData();
        if is_tree && !was_tree {
            self.expand(&iv.open.take());
        }
    }

    fn expanded(&self) -> Vec<Mark> {
        let outline = &self.ivars().outline;
        let rows = 0..outline.numberOfRows() as usize;
        let open = rows.filter_map(|row| self.at_row(row));
        open.filter(|id| {
            let item = self.item(*id);
            // SAFETY: the item is one of the outline.
            unsafe { outline.isItemExpanded(Some(&item)) }
        })
        .collect()
    }

    fn expand(&self, folders: &[Mark]) {
        for id in folders {
            let item = self.item(*id);
            // SAFETY: the item is one of the outline.
            unsafe { self.ivars().outline.expandItem(Some(&item)) };
        }
    }

    /// Looks at the ones that go below `item`, or at the first level.
    fn inside<T>(&self, item: Option<&AnyObject>, look: impl FnOnce(&[Mark]) -> T) -> T {
        let Some(item) = item else {
            return look(
                self.ivars()
                    .found
                    .borrow()
                    .as_deref()
                    .unwrap_or(&[BAR, OTHER]),
            );
        };
        let tree = self.browser().bookmarks().kept.now();
        let inside = tree.get(mark(item)).map_or(&[][..], Node::inside);
        look(&inside.iter().map(|node| node.id).collect::<Vec<_>>())
    }

    fn item(&self, id: Mark) -> Retained<NSNumber> {
        let mut items = self.ivars().items.borrow_mut();
        let new = || NSNumber::new_u64(id.number());
        items.entry(id).or_insert_with(new).clone()
    }

    fn is_folder(&self, id: Mark) -> bool {
        let tree = self.browser().bookmarks().kept.now();
        tree.get(id).is_some_and(Node::is_folder)
    }

    fn run(&self, action: Action) {
        self.browser().run_from_window(Command::Bookmarks(action));
    }

    fn at_row(&self, row: usize) -> Option<Mark> {
        let item = self.ivars().outline.itemAtRow(row as NSInteger)?;
        Some(mark(&item))
    }

    fn selected(&self) -> Vec<Mark> {
        let outline = &self.ivars().outline;
        let rows = outline.selectedRowIndexes();
        let all = 0..outline.numberOfRows() as usize;
        all.filter(|row| rows.containsIndex(*row))
            .filter_map(|row| self.at_row(row))
            .collect()
    }

    fn select(&self, ids: &[Mark]) {
        let outline = &self.ivars().outline;
        let rows = NSMutableIndexSet::new();
        for id in ids {
            let item = self.item(*id);
            // SAFETY: the item is one of the outline.
            let row = unsafe { outline.rowForItem(Some(&item)) };
            if let Ok(row) = usize::try_from(row) {
                rows.addIndex(row);
            }
        }
        outline.selectRowIndexes_byExtendingSelection(&rows, false);
    }

    /// The one at `row`, or the last one.
    fn select_row(&self, row: usize) {
        let outline = &self.ivars().outline;
        let Some(last) = (outline.numberOfRows() as usize).checked_sub(1) else {
            return;
        };
        let row = row.min(last);
        outline.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(row), false);
        outline.scrollRowToVisible(row as NSInteger);
    }

    /// Without new tabs it opens only the first one, in the tab in front. A folder shows what it has or hides it.
    fn open(&self, in_new_tabs: bool) {
        let iv = self.ivars();
        let selected = self.selected();
        if let [id] = selected[..]
            && self.is_folder(id)
        {
            if in_new_tabs {
                return self.run(Action::OpenAll(id));
            }
            let item = self.item(id);
            // SAFETY: the item is one of the outline.
            unsafe {
                if iv.outline.isItemExpanded(Some(&item)) {
                    iv.outline.collapseItem(Some(&item));
                } else {
                    iv.outline.expandItem(Some(&item));
                }
            }
            return;
        }
        let pages = selected.into_iter().filter(|id| !self.is_folder(*id));
        if in_new_tabs {
            // Each one goes right behind the tab in front, so the last one is the first.
            let pages: Vec<Mark> = pages.take(MOST_TABS).collect();
            for id in pages.into_iter().rev() {
                self.run(Action::Open(id, Behind::Yes));
            }
        } else if let Some(id) = pages.into_iter().next() {
            self.run(Action::Open(id, Behind::No));
            iv.browser.window().makeKeyAndOrderFront(None);
        }
    }

    /// Lets a person write in the place of a name or an address.
    fn edit(&self, id: Mark, column: &str) {
        let outline = &self.ivars().outline;
        let place = self.browser().bookmarks().kept.now().place(id);
        if let Some((folder, _)) = place {
            self.expand(&[folder]);
        }
        self.select(&[id]);
        let item = self.item(id);
        // SAFETY: as above.
        let row = unsafe { outline.rowForItem(Some(&item)) };
        let column = outline.columnWithIdentifier(&NSString::from_str(column));
        if row >= 0 && column >= 0 {
            outline.scrollRowToVisible(row);
            outline.editColumn_row_withEvent_select(column, row, None, true);
        }
    }

    /// Takes what somebody wrote in `field`. What cannot be kept goes back to what it was.
    fn keep(&self, field: &NSTextField) {
        let outline = &self.ivars().outline;
        let (row, column) = (outline.rowForView(field), outline.columnForView(field));
        let Some(id) = usize::try_from(row).ok().and_then(|row| self.at_row(row)) else {
            return;
        };
        let text = field.stringValue().to_string();
        let is_name = column == outline.columnWithIdentifier(&NSString::from_str(NAME));
        let old = self.text(id, is_name);
        if text == old {
            return;
        }
        self.run(if is_name {
            Action::Rename(id, text)
        } else {
            Action::Redirect(id, text)
        });
        if self.text(id, is_name) == old {
            field.setStringValue(&NSString::from_str(&old));
        }
    }

    /// What the list says of a bookmark.
    fn text(&self, id: Mark, is_name: bool) -> String {
        let tree = self.browser().bookmarks().kept.now();
        let node = tree.get(id);
        let text = node.map(|node| match (is_name, &node.kind) {
            (true, _) => node.label(),
            (false, Kind::Page(address)) => address,
            (false, Kind::Folder(_)) => "",
        });
        text.unwrap_or_default().into()
    }

    fn cell(
        &self,
        outline: &NSOutlineView,
        column: &NSTableColumn,
        id: Mark,
    ) -> Option<Retained<NSTableCellView>> {
        let name = column.identifier();
        let is_name = name.to_string() == NAME;
        // SAFETY: only this function makes views for the outline.
        let used = unsafe { outline.makeViewWithIdentifier_owner(&name, None) };
        let cell = used
            .and_then(|view| view.downcast::<NSTableCellView>().ok())
            .unwrap_or_else(|| self.new_cell(&name, is_name));
        let text = self.text(id, is_name);
        let is_folder = self.is_folder(id);
        // SAFETY: the cell has both views.
        unsafe {
            if let Some(field) = cell.textField() {
                field.setStringValue(&NSString::from_str(&text));
                let can_edit = ![BAR, OTHER].contains(&id) && (is_name || !is_folder);
                field.setEditable(can_edit);
            }
            if let Some(image) = cell.imageView() {
                let picture = if is_folder {
                    folder_image()
                } else {
                    page_image()
                };
                image.setImage(picture.as_deref());
            }
        }
        cell.setToolTip(Some(&NSString::from_str(&text)));
        Some(cell)
    }

    fn new_cell(&self, name: &NSString, has_image: bool) -> Retained<NSTableCellView> {
        let mtm = self.mtm();
        let field = NSTextField::labelWithString(ns_string!(""), mtm);
        field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        // SAFETY: `BookmarkWindow` outlives the field.
        unsafe { field.setDelegate(Some(ProtocolObject::from_ref(self))) };
        let cell = NSTableCellView::new(mtm);
        cell.setIdentifier(Some(name));
        field.setTranslatesAutoresizingMaskIntoConstraints(false);
        cell.addSubview(&field);
        // SAFETY: the field is in the cell, which keeps it.
        unsafe { cell.setTextField(Some(&field)) };
        let mut start = 0.0;
        if has_image {
            let image = NSImageView::new(mtm);
            image.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
            image.setTranslatesAutoresizingMaskIntoConstraints(false);
            cell.addSubview(&image);
            // SAFETY: as above.
            unsafe { cell.setImageView(Some(&image)) };
            NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
                image
                    .leadingAnchor()
                    .constraintEqualToAnchor(&cell.leadingAnchor()),
                image
                    .centerYAnchor()
                    .constraintEqualToAnchor(&cell.centerYAnchor()),
                image.widthAnchor().constraintEqualToConstant(18.0),
            ]));
            start = 24.0;
        } else {
            field.setTextColor(Some(&NSColor::secondaryLabelColor()));
        }
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
            field
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&cell.leadingAnchor(), start),
            field
                .trailingAnchor()
                .constraintEqualToAnchor(&cell.trailingAnchor()),
            field
                .centerYAnchor()
                .constraintEqualToAnchor(&cell.centerYAnchor()),
        ]));
        cell
    }

    /// For the row under the pointer, which gets selected when it was not.
    fn menu_at(&self, row: NSInteger) -> Option<Retained<NSMenu>> {
        let row = usize::try_from(row).ok()?;
        let id = self.at_row(row)?;
        if !self.selected().contains(&id) {
            self.select_row(row);
        }
        let menus = self.browser().bookmarks().menus();
        Some(menus.menu_in_window(id, self.selected(), self))
    }

    /// What a drag carries: for another app, the address.
    fn dragged(&self, id: Mark) -> Option<Retained<NSPasteboardItem>> {
        if [BAR, OTHER].contains(&id) {
            return None;
        }
        let item = NSPasteboardItem::new();
        let number = NSString::from_str(&id.number().to_string());
        item.setString_forType(&number, &NSString::from_str(DRAGGED));
        if !self.is_folder(id) {
            let address = NSString::from_str(&self.text(id, false));
            // SAFETY: the types are constants of AppKit.
            unsafe {
                item.setString_forType(&address, NSPasteboardTypeURL);
                item.setString_forType(&address, NSPasteboardTypeString);
            }
        }
        Some(item)
    }

    fn drop_in(&self, folder: Mark, index: usize, ids: &[Mark]) -> bool {
        let action = Action::Move(ids.to_vec(), folder, index);
        let is_moved = self.browser().run(Command::Bookmarks(action)).is_ok();
        if is_moved {
            self.select(ids);
        }
        is_moved
    }

    /// Only what comes from this window: the numbers of another run mean something else.
    fn dropped(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> Vec<Mark> {
        let source = info.draggingSource();
        let is_own = source.is_some_and(|source| ptr::addr_eq(&*source, &*self.ivars().outline));
        let items = info.draggingPasteboard().pasteboardItems();
        let items = items.filter(|_| is_own).into_iter().flatten();
        let kind = NSString::from_str(DRAGGED);
        let numbers = items.filter_map(|item| item.stringForType(&kind));
        numbers
            .filter_map(|number| number.to_string().parse().ok())
            .collect()
    }

    fn is_search(&self, notification: &NSNotification) -> bool {
        let field = notification.object();
        field.is_some_and(|field| ptr::addr_eq(&*field, &*self.ivars().search))
    }
}

fn page_image() -> Option<Retained<NSImage>> {
    let name = ns_string!("globe");
    NSImage::imageWithSystemSymbolName_accessibilityDescription(name, Some(ns_string!("Página")))
}

/// The bookmark of an item of the outline.
fn mark(item: &AnyObject) -> Mark {
    let number = item.downcast_ref::<NSNumber>();
    Mark::from(number.map_or(0, NSNumber::as_u64))
}

/// For an automated run.
impl BookmarkWindow {
    /// The name, the address and the level of each row, and whether it is selected.
    pub fn shown(&self) -> Vec<(String, String, NSInteger, bool)> {
        let outline = &self.ivars().outline;
        let selected = self.selected();
        let rows = 0..outline.numberOfRows() as usize;
        let ids = rows.filter_map(|row| self.at_row(row).map(|id| (row, id)));
        ids.map(|(row, id)| {
            (
                self.text(id, true),
                self.text(id, false),
                outline.levelForRow(row as NSInteger),
                selected.contains(&id),
            )
        })
        .collect()
    }

    /// As if a person typed `text` in the search.
    pub fn write(&self, text: &str) {
        self.ivars()
            .search
            .setStringValue(&NSString::from_str(text));
        self.search();
    }

    pub fn menu_of_row(&self, row: NSInteger) -> Option<Retained<NSMenu>> {
        self.menu_at(row)
    }

    /// Writes in what is being edited, and ends with Return. Returns false when nothing is.
    pub fn write_in_place(&self, text: &str) -> bool {
        let editor = self.window().firstResponder();
        let editor = editor.and_then(|editor| editor.downcast::<NSTextView>().ok());
        let Some(editor) = editor.filter(|editor| editor.isFieldEditor()) else {
            return false;
        };
        let all = NSRange::new(0, editor.string().length());
        // SAFETY: the methods take a string and any sender.
        unsafe {
            editor.insertText_replacementRange(&NSString::from_str(text), all);
            editor.insertNewline(None);
        }
        true
    }

    /// Undo of the menu bar, while the list has the focus.
    pub fn undo(&self) {
        self.window()
            .makeFirstResponder(Some(&self.ivars().outline));
        // SAFETY: the action takes any sender.
        unsafe {
            self.window()
                .firstResponder()
                .map(|focus| focus.tryToPerform_with(sel!(undo:), None))
        };
    }
}
