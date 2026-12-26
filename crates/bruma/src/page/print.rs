//! Printing the page in front, or the part of it that asks for it.

use std::cell::RefCell;
use std::ptr;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{msg_send, sel};
use objc2_app_kit::{NSPrintInfo, NSPrintOperation};
use objc2_foundation::{NSString, ns_string};
use objc2_web_kit::WKWebView;

use crate::browser::Browser;

/// What the page waits for after `window.print()`.
pub type Printing = RefCell<Option<RcBlock<dyn Fn()>>>;

impl Browser {
    pub fn print(&self, page: &WKWebView) {
        // SAFETY: called with an object of the right class.
        let operation =
            unsafe { page.printOperationWithPrintInfo(&NSPrintInfo::sharedPrintInfo()) };
        self.show_print_panel(page, &operation);
    }

    /// For `window.print()`. `frame` is the one that asks, and `done` lets it go on.
    pub fn print_frame(&self, page: &WKWebView, frame: &AnyObject, done: &DynBlock<dyn Fn()>) {
        // A page out of sight cannot ask, and one that goes on would close its window before it is printed.
        if !self.can_ask(page) {
            return done.call(());
        }
        if self.awake(page, |awake| awake.dialogs.may_print()) == Some(false) {
            return done.call(());
        }
        self.printing().replace(Some(done.copy()));
        let of_frame = sel!(_printOperationWithPrintInfo:forFrame:);
        if page.respondsToSelector(of_frame) {
            let info = NSPrintInfo::sharedPrintInfo();
            // SAFETY: it exists, and `frame` is what WebKit gave for it.
            let operation: Option<Retained<NSPrintOperation>> =
                unsafe { msg_send![page, _printOperationWithPrintInfo: &*info, forFrame: frame] };
            match operation {
                Some(operation) => self.show_print_panel(page, &operation),
                None => self.printed(),
            }
        } else {
            self.print(page);
        }
    }

    fn show_print_panel(&self, page: &WKWebView, operation: &NSPrintOperation) {
        // Without a size it prints nothing.
        if let Some(view) = operation.view() {
            view.setFrame(page.bounds());
        }
        // SAFETY: a plain getter.
        let title = unsafe { page.title() }.unwrap_or_else(NSString::new);
        // The system keeps a list of what it printed.
        let title = self.privacy_of(page).lasting(title);
        operation.setJobTitle(Some(title.as_deref().map_or(ns_string!("Bruma"), |t| &**t)));
        // SAFETY: `Browser` implements the selector and lives as long as the app.
        unsafe {
            operation.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
                self.window(),
                Some(self),
                Some(sel!(printOperationDidRun:success:contextInfo:)),
                ptr::null_mut(),
            );
        }
    }

    pub fn printed(&self) {
        if let Some(done) = self.printing().take() {
            done.call(());
        }
    }
}
