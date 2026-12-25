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

const HEIGHT: f64 = 36.0;
const SCRIPT: &str = include_str!("find.js");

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
    bar: Retained<NSVisualEffectView>,
    field: Retained<NSSearchField>,
    nothing: Retained<NSTextField>,
    /// The one that the bar is open for.
    page: RefCell<Option<Page>>,
    /// Only the answer to the last search counts.
    searches: Cell<usize>,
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
        let nothing = NSTextField::labelWithString(ns_string!("Sin resultados"), mtm);
        nothing.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let this = Self::alloc(mtm).set_ivars(Ivars {
            content: content.retain(),
            bar: NSVisualEffectView::new(mtm),
            field: NSSearchField::new(mtm),
            nothing,
            page: RefCell::default(),
            searches: Cell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.fill_bar();
        this
    }

    fn fill_bar(&self) {
        let iv = self.ivars();
        iv.field
            .setPlaceholderString(Some(ns_string!("Buscar en la página")));
        // SAFETY: both last as long as the window.
        unsafe {
            iv.field.setDelegate(Some(ProtocolObject::from_ref(self)));
        }
        let button = |symbol: &str, label: &str, action| {
            let label = NSString::from_str(label);
            let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(symbol),
                Some(&label),
            );
            let image = image.expect("a symbol of the system");
            // SAFETY: `Finder` implements every action.
            let button = unsafe {
                NSButton::buttonWithImage_target_action(
                    &image,
                    Some(self),
                    Some(action),
                    self.mtm(),
                )
            };
            button.setToolTip(Some(&label));
            button
        };
        // SAFETY: `Finder` implements the action.
        let done = unsafe {
            NSButton::buttonWithTitle_target_action(
                ns_string!("Listo"),
                Some(self),
                Some(sel!(done:)),
                self.mtm(),
            )
        };
        let row = NSStackView::new(self.mtm());
        row.setSpacing(8.0);
        let views: [&NSView; 5] = [
            &iv.nothing,
            &iv.field,
            &button("chevron.left", "Anterior", sel!(previous:)),
            &button("chevron.right", "Siguiente", sel!(next:)),
            &done,
        ];
        for view in views {
            row.addArrangedSubview(view);
        }
        row.setTranslatesAutoresizingMaskIntoConstraints(false);
        iv.bar.addSubview(&row);
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
            iv.field.widthAnchor().constraintEqualToConstant(260.0),
            row.centerYAnchor()
                .constraintEqualToAnchor(&iv.bar.centerYAnchor()),
            row.trailingAnchor()
                .constraintEqualToAnchor_constant(&iv.bar.trailingAnchor(), -12.0),
        ]));
        iv.bar.setMaterial(NSVisualEffectMaterial::HeaderView);
        iv.bar.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin,
        );
    }

    /// The text of the last time stays, selected, ready to be used or replaced.
    pub fn open(&self, page: &Page) {
        let iv = self.ivars();
        if !self.is_open() {
            iv.page.replace(Some(page.clone()));
            iv.nothing.setHidden(true);
            let mut bar = iv.content.bounds();
            bar.origin.y = bar.size.height - HEIGHT;
            bar.size.height = HEIGHT;
            iv.bar.setFrame(bar);
            iv.content.addSubview(&iv.bar);
            page.setFrame(self.page_area());
        }
        // SAFETY: the action takes any sender.
        unsafe { iv.field.selectText(None) };
    }

    pub fn close(&self) {
        let Some(page) = self.ivars().page.take() else {
            return;
        };
        self.ivars().searches.set(self.ivars().searches.get() + 1);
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

    /// Where the page goes: everything, or what is below the bar.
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

    /// Whether the bar says that there is no such text.
    pub fn found_nothing(&self) -> bool {
        self.is_open() && !self.ivars().nothing.isHidden()
    }

    pub fn search(&self, step: Step) {
        let iv = self.ivars();
        let Some(page) = iv.page.borrow().clone() else {
            return;
        };
        let text = iv.field.stringValue();
        let search = iv.searches.get() + 1;
        iv.searches.set(search);
        let (this, found_in) = (self.retain(), page.clone());
        let done = RcBlock::new(move |result: std::ptr::NonNull<WKFindResult>| {
            if this.ivars().searches.get() != search {
                return;
            }
            // SAFETY: WebKit passes a valid object.
            let found = unsafe { result.as_ref().matchFound() };
            let is_empty = this.ivars().field.stringValue().is_empty();
            this.ivars().nothing.setHidden(found || is_empty);
            paint(&found_in, found);
        });
        // SAFETY: WebKit calls the block once.
        unsafe {
            if step == Step::Here {
                // WebKit looks after what is selected, so it would leave the match that still fits.
                let start =
                    ns_string!("getSelection().rangeCount && getSelection().collapseToStart()");
                page.evaluateJavaScript_completionHandler(start, None);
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
