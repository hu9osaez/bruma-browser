//! The area below the rows of the window: the page, and at its left the column with the tabs when a person wants one.

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::settings::Side;

use crate::browser::Browser;
use crate::ui::theme;

const LEAST: f64 = 140.0;
const MOST: f64 = 400.0;
/// In a narrow window the column gives its room to the page before the page is narrower than this.
const LEAST_PAGE: f64 = 240.0;
/// Where the pointer can take the edge.
const EDGE: f64 = 6.0;

pub struct Column {
    /// The web view and everything on it. WebKit puts its inspector next to the page here.
    page: Retained<NSView>,
    edge: Retained<Edge>,
}

#[derive(Default)]
pub struct Ivars {
    browser: OnceCell<Retained<Browser>>,
}

define_class!(
    /// The end of the column, that changes its width.
    // SAFETY: NSView has no subclassing requirements, and `Edge` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Edge;

    unsafe impl NSObjectProtocol for Edge {}

    impl Edge {
        #[unsafe(method(drawRect:))]
        fn draw(&self, _dirty: NSRect) {
            theme::line().setFill();
            let mut line = self.bounds();
            line.origin.x = line.size.width - 1.0;
            line.size.width = 1.0;
            NSBezierPath::fillRect(line);
        }

        #[unsafe(method(resetCursorRects))]
        fn set_cursor(&self) {
            self.addCursorRect_cursor(self.bounds(), &NSCursor::columnResizeCursor());
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        /// Without this the press would go on to the window.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {}

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.browser().give_column(event.locationInWindow().x);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            self.browser().keep_column();
        }
    }
);

impl Edge {
    fn browser(&self) -> &Browser {
        self.ivars().browser.get().expect("the browser is open")
    }
}

impl Column {
    pub fn new(window: &NSWindow) -> Self {
        let mtm = window.mtm();
        let edge = Edge::alloc(mtm).set_ivars(Ivars::default());
        // SAFETY: the signature of NSView's initializer.
        let edge: Retained<Edge> = unsafe { msg_send![super(edge), init] };
        let page = NSView::new(mtm);
        let content = content(window);
        page.setFrame(content.bounds());
        page.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        edge.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
        content.addSubview(&page);
        Self { page, edge }
    }

    /// Nobody touches the edge before this.
    pub fn connect_browser(&self, browser: &Browser) {
        let _ = self.edge.ivars().browser.set(browser.retain());
    }

    pub fn page_area(&self) -> &NSView {
        &self.page
    }
}

impl Browser {
    pub fn toggle_column(&self) {
        self.settings().change(|now| {
            now.side = match now.side {
                Side::Top => Side::Left,
                Side::Left => Side::Top,
            }
        });
        self.arrange();
        self.settings_changed();
    }

    /// Puts the tabs and the address where the settings say. The page only changes its size.
    pub fn arrange(&self) {
        let (window, strip) = (self.window(), self.strip());
        let bar = self.bar().view();
        let is_column = self.settings().now().side == Side::Left;
        if is_column {
            self.rows().show(window, bar, None);
            strip.set_column(true);
            strip.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
            let content = content(window);
            content.addSubview(strip);
            content.addSubview(&self.column().edge);
        } else {
            self.column().edge.removeFromSuperview();
            strip.removeFromSuperview();
            strip.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
            strip.set_column(false);
            self.rows().show(window, strip, Some(bar));
        }
        self.place_bookmark_bar();
        self.place_column();
    }

    pub fn place_column(&self) {
        let (side, width) = {
            let now = self.settings().now();
            (now.side, now.column_width)
        };
        match side {
            Side::Top => self.lay(0.0),
            Side::Left => self.lay(self.possible(width)),
        }
        self.rows().fit(self.window());
    }

    /// While a person moves the edge.
    fn give_column(&self, width: f64) {
        self.lay(self.possible(width));
    }

    /// When they let go. A click that does not move the edge keeps the width that a narrow window has no room for.
    fn keep_column(&self) {
        let width = self.strip().frame().size.width;
        let own = self.settings().now().column_width;
        if width != self.possible(own) {
            self.settings().change(|now| now.column_width = width);
        }
    }

    fn possible(&self, width: f64) -> f64 {
        let room = content(self.window()).bounds().size.width - LEAST_PAGE;
        width.round().clamp(LEAST, MOST.min(room.max(LEAST)))
    }

    fn lay(&self, width: f64) {
        let all = content(self.window()).bounds().size;
        let part = |x, width| NSRect::new(NSPoint::new(x, 0.0), NSSize::new(width, all.height));
        if width > 0.0 {
            self.strip().setFrame(part(0.0, width));
            self.column().edge.setFrame(part(width - EDGE, EDGE));
        }
        let frame = part(width, all.width - width);
        self.column().page.setFrame(frame);
    }
}

fn content(window: &NSWindow) -> Retained<NSView> {
    window.contentView().expect("a window has a content view")
}
