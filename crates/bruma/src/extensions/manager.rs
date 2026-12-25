//! The window with the installed extensions. It only shows them: what its controls do are commands of the browser.

use std::cell::RefCell;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_extensions::package::Id;

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::extensions::{Status, Summary};

const SIZE: NSSize = NSSize::new(560.0, 380.0);
const MARGIN: f64 = 20.0;
const ICON_SIZE: f64 = 32.0;
/// In seconds, and only while the window is open.
const REFRESH_EVERY: f64 = 2.0;

pub struct Ivars {
    browser: Retained<Browser>,
    window: Retained<NSWindow>,
    list: Retained<List>,
    /// What is in the list, with the line that says how each extension is.
    rows: RefCell<Vec<(Id, Retained<NSTextField>)>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
}

define_class!(
    /// A stack that starts at the top of its scroll view.
    // SAFETY: NSStackView has no subclassing requirements, and `List` does not implement `Drop`.
    #[unsafe(super(NSStackView))]
    #[thread_kind = MainThreadOnly]
    pub struct List;

    impl List {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Manager` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Manager;

    unsafe impl NSObjectProtocol for Manager {}

    unsafe impl NSWindowDelegate for Manager {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            if let Some(timer) = self.ivars().timer.take() {
                timer.invalidate();
            }
        }
    }

    impl Manager {
        #[unsafe(method(install:))]
        fn install(&self, _sender: &AnyObject) {
            self.run(Command::ChooseExtension);
        }

        #[unsafe(method(toggle:))]
        fn toggle(&self, control: &NSControl) {
            self.run_for(control, Command::ToggleExtension);
        }

        #[unsafe(method(showOptions:))]
        fn show_options(&self, control: &NSControl) {
            self.run_for(control, Command::ShowExtensionOptions);
        }

        #[unsafe(method(remove:))]
        fn remove(&self, control: &NSControl) {
            self.run_for(control, Command::RemoveExtension);
        }
    }
);

impl Manager {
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
        window.setTitle(ns_string!("Extensiones"));
        window.setContentMinSize(NSSize::new(440.0, 220.0));
        window.setRestorable(false);
        window.center();

        // SAFETY: the signature of NSView's initializer.
        let list: Retained<List> = unsafe { msg_send![List::alloc(mtm), init] };
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            window,
            list,
            rows: RefCell::default(),
            timer: RefCell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.fill_window();
        this
    }

    fn fill_window(&self) {
        let iv = self.ivars();
        let mtm = self.mtm();
        iv.window.setDelegate(Some(ProtocolObject::from_ref(self)));
        iv.list
            .setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        iv.list.setSpacing(16.0);
        iv.list.setEdgeInsets(NSEdgeInsets {
            top: MARGIN,
            left: MARGIN,
            bottom: MARGIN,
            right: MARGIN,
        });
        iv.list.setTranslatesAutoresizingMaskIntoConstraints(false);

        let scroll = NSScrollView::new(mtm);
        scroll.setDrawsBackground(false);
        scroll.setHasVerticalScroller(true);
        scroll.setDocumentView(Some(&iv.list));
        let line = NSBox::new(mtm);
        line.setBoxType(NSBoxType::Separator);
        let install = self.button("Instalar extensión…", sel!(install:), None);

        let content = iv
            .window
            .contentView()
            .expect("a window has a content view");
        let parts: [&NSView; 3] = [&scroll, &line, &install];
        for part in parts {
            part.setTranslatesAutoresizingMaskIntoConstraints(false);
            content.addSubview(part);
        }
        let clip = scroll.contentView();
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
            scroll
                .topAnchor()
                .constraintEqualToAnchor(&content.topAnchor()),
            scroll
                .leadingAnchor()
                .constraintEqualToAnchor(&content.leadingAnchor()),
            scroll
                .trailingAnchor()
                .constraintEqualToAnchor(&content.trailingAnchor()),
            line.topAnchor()
                .constraintEqualToAnchor(&scroll.bottomAnchor()),
            line.leadingAnchor()
                .constraintEqualToAnchor(&content.leadingAnchor()),
            line.trailingAnchor()
                .constraintEqualToAnchor(&content.trailingAnchor()),
            install
                .topAnchor()
                .constraintEqualToAnchor_constant(&line.bottomAnchor(), 12.0),
            install
                .trailingAnchor()
                .constraintEqualToAnchor_constant(&content.trailingAnchor(), -MARGIN),
            install
                .bottomAnchor()
                .constraintEqualToAnchor_constant(&content.bottomAnchor(), -12.0),
            iv.list
                .topAnchor()
                .constraintEqualToAnchor(&clip.topAnchor()),
            iv.list
                .leadingAnchor()
                .constraintEqualToAnchor(&clip.leadingAnchor()),
            iv.list
                .trailingAnchor()
                .constraintEqualToAnchor(&clip.trailingAnchor()),
        ]));
    }

    pub fn window(&self) -> &NSWindow {
        &self.ivars().window
    }

    pub fn show(&self) {
        self.window().makeKeyAndOrderFront(None);
        self.refresh();
        if self.ivars().timer.borrow().is_some() {
            return;
        }
        let this = self.retain();
        let check = RcBlock::new(move |_| this.refresh_memory());
        // SAFETY: the main thread schedules the timer and runs it.
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(REFRESH_EVERY, true, &check)
        };
        timer.setTolerance(REFRESH_EVERY / 5.0);
        self.ivars().timer.replace(Some(timer));
    }

    /// Makes the list again. A closed window does it when it opens.
    pub fn refresh(&self) {
        if !self.window().isVisible() {
            return;
        }
        let iv = self.ivars();
        for old in iv.list.arrangedSubviews() {
            old.removeFromSuperview();
        }
        let summaries = self.ivars().browser.extension_summaries();
        if summaries.is_empty() {
            let text = ns_string!(
                "No hay extensiones instaladas. Bruma acepta las de Chrome en un archivo .zip o .crx, o en una carpeta."
            );
            let label = NSTextField::wrappingLabelWithString(text, self.mtm());
            label.setTextColor(Some(&NSColor::secondaryLabelColor()));
            iv.list.addArrangedSubview(&label);
        }
        let rows = summaries.iter().map(|one| {
            let (row, status) = self.row(one);
            iv.list.addArrangedSubview(&row);
            row.widthAnchor()
                .constraintEqualToAnchor_constant(&iv.list.widthAnchor(), -2.0 * MARGIN)
                .setActive(true);
            (one.id.clone(), status)
        });
        let rows = rows.collect();
        iv.rows.replace(rows);
    }

    fn refresh_memory(&self) {
        let rows = self.ivars().rows.borrow().clone();
        for one in self.ivars().browser.extension_summaries() {
            if let Some((_, status)) = rows.iter().find(|(id, _)| *id == one.id) {
                status.setStringValue(&NSString::from_str(&describe(&one)));
            }
        }
    }

    fn row(&self, one: &Summary) -> (Retained<NSStackView>, Retained<NSTextField>) {
        let mtm = self.mtm();
        let icon = NSImageView::new(mtm);
        icon.setImage(one.icon.as_deref());
        for side in [icon.widthAnchor(), icon.heightAnchor()] {
            side.constraintEqualToConstant(ICON_SIZE).setActive(true);
        }

        let name = NSTextField::labelWithString(&NSString::from_str(&one.name), mtm);
        name.setFont(Some(
            &NSFont::boldSystemFontOfSize(NSFont::systemFontSize()),
        ));
        let status = NSTextField::labelWithString(&NSString::from_str(&describe(one)), mtm);
        status.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::smallSystemFontSize(),
        )));
        status.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let text = NSStackView::new(mtm);
        text.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        text.setAlignment(NSLayoutAttribute::Leading);
        text.setSpacing(2.0);
        for label in [&name, &status] {
            label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            // The buttons keep their size, and the text is what gives way.
            label.setContentCompressionResistancePriority_forOrientation(
                NSLayoutPriorityDefaultLow,
                NSLayoutConstraintOrientation::Horizontal,
            );
            text.addArrangedSubview(label);
        }

        let switch = NSSwitch::new(mtm);
        let is_on = one.status != Status::Off;
        switch.setState(if is_on {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        let label = NSString::from_str(&format!("Activar {}", one.name));
        switch.setAccessibilityLabel(Some(&label));
        self.connect(&switch, sel!(toggle:), Some(&one.id));

        let row = NSStackView::new(mtm);
        row.setSpacing(10.0);
        row.addView_inGravity(&icon, NSStackViewGravity::Leading);
        row.addView_inGravity(&text, NSStackViewGravity::Leading);
        if one.has_options {
            let options = self.button("Opciones", sel!(showOptions:), Some(&one.id));
            row.addView_inGravity(&options, NSStackViewGravity::Trailing);
        }
        let remove = self.button("Quitar", sel!(remove:), Some(&one.id));
        row.addView_inGravity(&remove, NSStackViewGravity::Trailing);
        row.addView_inGravity(&switch, NSStackViewGravity::Trailing);
        (row, status)
    }

    fn button(&self, title: &str, action: Sel, id: Option<&Id>) -> Retained<NSButton> {
        let button = NSButton::new(self.mtm());
        button.setTitle(&NSString::from_str(title));
        button.setBezelStyle(NSBezelStyle::Push);
        self.connect(&button, action, id);
        button
    }

    /// The control carries the identity of the extension that it is for.
    fn connect(&self, control: &NSControl, action: Sel, id: Option<&Id>) {
        let id = id.map(|id| NSString::from_str(id.as_str()));
        control.setIdentifier(id.as_deref());
        // SAFETY: `Manager` implements every action.
        unsafe {
            control.setTarget(Some(self));
            control.setAction(Some(action));
        }
    }

    fn run_for(&self, control: &NSControl, command: impl Fn(Id) -> Command) {
        let id = control.identifier();
        if let Some(id) = id.and_then(|id| Id::parse(&id.to_string())) {
            self.run(command(id));
        }
    }

    fn run(&self, command: Command) {
        self.ivars().browser.run_from_window(command);
    }
}

fn describe(one: &Summary) -> String {
    let status = match (one.status, one.memory_mb) {
        (Status::Off, _) => "Desactivada".into(),
        (Status::Loading, _) => "Cargando…".into(),
        (Status::Broken, _) => "No se pudo cargar".into(),
        (Status::On, None) => "En reposo".into(),
        (Status::On, Some(mb)) => format!("{mb:.0} MB"),
    };
    format!("Versión {} · {status}", one.version)
}
