//! The bar that looks for a text in the page in front.
//!
//! macOS has one, but with a web page it never scrolls to what it finds.

use std::cell::{Cell, RefCell};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::{WKFindConfiguration, WKFindResult, WKWebView};

use crate::page::sleep;
use crate::page::tab::Page;
use crate::ui::button::HandButton;
use crate::ui::layout::activate;
use crate::ui::theme;

const HEIGHT: f64 = 40.0;
/// Of the field, and how narrow it gets before something else has to leave.
const FIELD: f64 = 240.0;
const NARROW: f64 = 160.0;
const MARGIN: f64 = 12.0;
const BUTTON: f64 = 28.0;
const SCRIPT: &str = include_str!("find.js");
const START: &str = include_str!("find_start.js");

#[derive(Clone, Copy, PartialEq)]
pub enum Step {
    /// From where the last match starts, for a text that is still being typed.
    Here,
    Next,
    Previous,
}

pub struct Ivars {
    /// What the bar and the page share.
    content: Retained<NSView>,
    bar: Retained<NSView>,
    field: Retained<NSSearchField>,
    nothing: Retained<NSTextField>,
    /// To the match before and to the next one. Without any there is nowhere to go.
    steps: [Retained<HandButton>; 2],
    page: RefCell<Option<Page>>,
    /// Only the answer to the last search counts.
    searches: Cell<usize>,
    /// WebKit has not answered the last one. It does them one by one, and each can read the whole page.
    is_searching: Cell<bool>,
    /// The text changed since then. Only what it says at the end is worth another search.
    is_behind: Cell<bool>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Finder` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Finder;

    unsafe impl NSObjectProtocol for Finder {}

    unsafe impl NSControlTextEditingDelegate for Finder {
        #[unsafe(method(controlTextDidChange:))]
        fn text_changed(&self, _notification: &NSNotification) {
            self.search(Step::Here);
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn key(&self, _control: &NSControl, _editor: &NSTextView, action: Sel) -> bool {
            if action == sel!(insertNewline:) {
                let keys = NSEvent::modifierFlags_class();
                let back = keys.contains(NSEventModifierFlags::Shift);
                self.search(if back { Step::Previous } else { Step::Next });
                true
            } else if action == sel!(cancelOperation:) {
                self.close();
                true
            } else {
                false
            }
        }
    }

    unsafe impl NSTextFieldDelegate for Finder {}

    unsafe impl NSSearchFieldDelegate for Finder {}

    impl Finder {
        #[unsafe(method(next:))]
        fn next(&self, _sender: &AnyObject) {
            self.search(Step::Next);
        }

        #[unsafe(method(previous:))]
        fn previous(&self, _sender: &AnyObject) {
            self.search(Step::Previous);
        }

        #[unsafe(method(done:))]
        fn done(&self, _sender: &AnyObject) {
            self.close();
        }
    }
);

impl Finder {
    pub fn new(content: &NSView) -> Retained<Self> {
        let mtm = content.mtm();
        let nothing = theme::label(ns_string!(""), mtm);
        nothing.setTextColor(Some(&theme::danger()));
        let this = Self::alloc(mtm).set_ivars(Ivars {
            content: content.retain(),
            bar: Retained::into_super(theme::filled(theme::FRAME, 0.0, mtm)),
            field: NSSearchField::new(mtm),
            nothing,
            steps: [HandButton::empty(mtm), HandButton::empty(mtm)],
            page: RefCell::default(),
            searches: Cell::default(),
            is_searching: Cell::default(),
            is_behind: Cell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.fill_bar();
        this
    }

    fn fill_bar(&self) {
        let iv = self.ivars();
        iv.field.setPlaceholderString(Some(&say!("find.title")));
        // SAFETY: both last as long as the window.
        unsafe {
            iv.field.setDelegate(Some(ProtocolObject::from_ref(self)));
        }
        let done = HandButton::new(&t!("common.done"), self, sel!(done:), self.mtm());
        let [previous, next] = &iv.steps;
        previous.become_symbol("chevron.left", &t!("find.previous"), self, sel!(previous:));
        next.become_symbol("chevron.right", &t!("find.next"), self, sel!(next:));
        for step in &iv.steps {
            activate(&[
                step.widthAnchor().constraintEqualToConstant(BUTTON),
                step.heightAnchor().constraintEqualToConstant(BUTTON),
            ]);
        }
        let row = NSStackView::new(self.mtm());
        row.setSpacing(8.0);
        let views: [&NSView; 5] = [&iv.nothing, &iv.field, previous, next, &done];
        for view in views {
            row.addArrangedSubview(view);
        }
        row.setTranslatesAutoresizingMaskIntoConstraints(false);
        iv.bar.addSubview(&row);
        let line = theme::thin_line(self.mtm());
        line.setTranslatesAutoresizingMaskIntoConstraints(false);
        iv.bar.addSubview(&line);
        let field = iv.field.widthAnchor();
        let wide = field.constraintEqualToConstant(FIELD);
        wide.setPriority(NSLayoutPriorityDefaultLow);
        let start = row
            .leadingAnchor()
            .constraintGreaterThanOrEqualToAnchor_constant(&iv.bar.leadingAnchor(), MARGIN);
        start.setPriority(NSLayoutPriorityDefaultHigh);
        activate(&[
            wide,
            start,
            field.constraintGreaterThanOrEqualToConstant(NARROW),
            line.leadingAnchor()
                .constraintEqualToAnchor(&iv.bar.leadingAnchor()),
            line.trailingAnchor()
                .constraintEqualToAnchor(&iv.bar.trailingAnchor()),
            line.bottomAnchor()
                .constraintEqualToAnchor(&iv.bar.bottomAnchor()),
            line.heightAnchor().constraintEqualToConstant(1.0),
            row.centerYAnchor()
                .constraintEqualToAnchor(&iv.bar.centerYAnchor()),
            row.trailingAnchor()
                .constraintEqualToAnchor_constant(&iv.bar.trailingAnchor(), -MARGIN),
        ]);
        iv.bar.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin,
        );
    }

    /// What the last page did not have, this one can.
    pub fn forget(&self) {
        self.drop_answers();
        self.say(None);
    }

    /// An answer that is still on its way does not count.
    fn drop_answers(&self) {
        let iv = self.ivars();
        iv.searches.set(iv.searches.get() + 1);
        iv.is_searching.set(false);
        iv.is_behind.set(false);
    }

    /// Whether the page has the text. `None` while nobody knows.
    fn say(&self, found: Option<bool>) {
        let iv = self.ivars();
        let is_empty = iv.field.stringValue().is_empty();
        let nothing = theme::mistake(&t!("find.nothing"));
        iv.nothing.setStringValue(&nothing);
        iv.nothing.setHidden(found != Some(false));
        for step in &iv.steps {
            step.setEnabled(found != Some(false) && !is_empty);
        }
    }

    /// The text of the last time stays, selected, ready to be used or replaced.
    pub fn open(&self, page: &Page) {
        let iv = self.ivars();
        if !self.is_open() {
            iv.page.replace(Some(page.clone()));
            self.say(None);
            let mut bar = iv.content.bounds();
            bar.origin.y = bar.size.height - HEIGHT;
            bar.size.height = HEIGHT;
            iv.bar.setFrame(bar);
            // The line and what loads stay over it.
            iv.content
                .addSubview_positioned_relativeTo(&iv.bar, NSWindowOrderingMode::Below, None);
            page.setFrame(self.page_area());
        }
        // SAFETY: the action takes any sender.
        unsafe { iv.field.selectText(None) };
    }

    pub fn close(&self) {
        // The text as it was written stays selected in the page.
        self.catch_up();
        let Some(page) = self.ivars().page.take() else {
            return;
        };
        self.drop_answers();
        self.ivars().bar.removeFromSuperview();
        page.setFrame(self.page_area());
        paint(&page, false);
        // The field had the focus.
        if let Some(window) = page.window() {
            window.makeFirstResponder(Some(&page));
        }
    }

    pub fn is_open(&self) -> bool {
        self.ivars().page.borrow().is_some()
    }

    pub fn page_area(&self) -> NSRect {
        let mut area = self.ivars().content.bounds();
        if self.is_open() {
            area.size.height -= HEIGHT;
        }
        area
    }

    /// As if somebody typed it.
    pub fn write(&self, text: &str) {
        self.ivars().field.setStringValue(&NSString::from_str(text));
        self.search(Step::Here);
    }

    pub fn can_step(&self) -> bool {
        self.is_open() && self.ivars().steps.iter().all(|step| step.isEnabled())
    }

    pub fn found_nothing(&self) -> bool {
        self.is_open() && !self.ivars().nothing.isHidden()
    }

    /// Letters that wait for an answer go now.
    fn catch_up(&self) {
        let iv = self.ivars();
        if iv.is_behind.take() {
            iv.is_searching.set(false);
            self.search(Step::Here);
        }
    }

    pub fn search(&self, step: Step) {
        let iv = self.ivars();
        let Some(page) = iv.page.borrow().clone() else {
            return;
        };
        if step == Step::Here && iv.is_searching.get() {
            iv.is_behind.set(true);
            return;
        }
        // The next match is the one after what is written now.
        self.catch_up();
        let text = iv.field.stringValue();
        let search = iv.searches.get() + 1;
        iv.searches.set(search);
        iv.is_searching.set(true);
        let (this, found_in) = (self.retain(), page.clone());
        let done = RcBlock::new(move |result: std::ptr::NonNull<WKFindResult>| {
            if this.ivars().searches.get() != search {
                return;
            }
            this.ivars().is_searching.set(false);
            if this.ivars().is_behind.take() {
                return this.search(Step::Here);
            }
            // SAFETY: WebKit passes a valid object.
            let found = unsafe { result.as_ref().matchFound() };
            let is_empty = this.ivars().field.stringValue().is_empty();
            this.say((!is_empty).then_some(found));
            paint(&found_in, found);
        });
        // SAFETY: WebKit calls the block once.
        unsafe {
            if step == Step::Here {
                let start = format!("({START})({})", !text.is_empty());
                page.evaluateJavaScript_completionHandler(&NSString::from_str(&start), None);
            }
            let how = WKFindConfiguration::new(self.mtm());
            how.setBackwards(step == Step::Previous);
            page.findString_withConfiguration_completionHandler(&text, Some(&how), &done);
        }
    }
}

fn paint(page: &WKWebView, found: bool) {
    let code = format!("globalThis.brumaFound || (() => {{ {SCRIPT} }})(); brumaFound({found})");
    // SAFETY: no answer is needed.
    unsafe {
        page.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
            &NSString::from_str(&code),
            None,
            &sleep::world(page.mtm()),
            None,
        );
    }
}
