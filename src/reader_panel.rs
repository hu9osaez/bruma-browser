//! The buttons of the reading mode, at the end of the address, and the panel with how the articles look.
//! None of it is there until a page has something to read, and the panel goes away when it closes.

use std::cell::{Cell, OnceCell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use crate::article::{Change, Look};
use crate::bar::{BarButton, open_under};
use crate::browser::Browser;
use crate::command::Command;

const MARGIN: f64 = 16.0;

pub struct Ivars {
    browser: OnceCell<Retained<Browser>>,
    /// In an automated run other apps do not close the panel.
    automated: Cell<bool>,
    buttons: OnceCell<Buttons>,
    panel: RefCell<Option<Panel>>,
}

struct Buttons {
    read: Retained<BarButton>,
    look: Retained<BarButton>,
}

#[derive(Clone)]
struct Panel {
    popover: Retained<NSPopover>,
    look: Retained<NSSegmentedControl>,
    letter: Retained<NSSegmentedControl>,
    size: Retained<NSTextField>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `ReaderPanel` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct ReaderPanel;

    unsafe impl NSObjectProtocol for ReaderPanel {}

    unsafe impl NSPopoverDelegate for ReaderPanel {
        #[unsafe(method(popoverDidClose:))]
        fn closed(&self, _notification: &NSNotification) {
            if let Some(panel) = self.ivars().panel.take() {
                // AppKit is still using it.
                let _ = Retained::autorelease_ptr(panel.popover);
            }
        }
    }

    impl ReaderPanel {
        #[unsafe(method(read:))]
        fn read(&self, _sender: &AnyObject) {
            self.browser().run_from_window(Command::ToggleReader);
        }

        #[unsafe(method(showLook:))]
        fn show_look(&self, _sender: &AnyObject) {
            self.browser().run_from_window(Command::ShowReaderLook);
        }

        #[unsafe(method(changeLook:))]
        fn change_look(&self, sender: &NSSegmentedControl) {
            self.change(Change::Look(Look::ALL[sender.selectedSegment() as usize]));
        }

        #[unsafe(method(changeLetter:))]
        fn change_letter(&self, sender: &NSSegmentedControl) {
            self.change(Change::Serif(sender.selectedSegment() == 0));
        }

        #[unsafe(method(changeSize:))]
        fn change_size(&self, sender: &NSSegmentedControl) {
            self.change(if sender.selectedSegment() == 0 { Change::Smaller } else { Change::Larger });
        }
    }
);

impl ReaderPanel {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: OnceCell::new(),
            automated: Cell::default(),
            buttons: OnceCell::new(),
            panel: RefCell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }

    /// Nobody uses it before this.
    pub fn connect_browser(&self, browser: &Browser, automated: bool) {
        let _ = self.ivars().browser.set(browser.retain());
        self.ivars().automated.set(automated);
    }

    fn browser(&self) -> &Browser {
        self.ivars().browser.get().expect("the browser is open")
    }

    fn change(&self, change: Change) {
        self.browser()
            .run_from_window(Command::ChangeReader(change));
    }

    /// The first one opens and closes the mode, and the second one is only there while somebody reads.
    pub fn show(&self, has_article: bool, reading: bool) {
        let has_article = has_article || reading;
        if !reading {
            self.close();
        }
        let address = self.browser().address_field();
        if self.ivars().buttons.get().is_none() && !has_article {
            return;
        }
        let buttons = self.ivars().buttons.get_or_init(|| {
            let button = |action| BarButton::new(Some(self), action, self.mtm());
            let buttons = Buttons {
                read: button(sel!(read:)),
                look: button(sel!(showLook:)),
            };
            dress(&buttons.look, "textformat.size", "Aspecto de la lectura");
            buttons
        });
        if reading {
            dress(&buttons.read, "book.fill", "Salir del modo lectura");
        } else {
            dress(&buttons.read, "book", "Modo lectura");
        }
        buttons
            .read
            .setContentTintColor(reading.then(NSColor::controlAccentColor).as_deref());
        let end: &[&NSView] = match (has_article, reading) {
            (_, true) => &[&buttons.look, &buttons.read],
            (true, false) => &[&buttons.read],
            _ => &[],
        };
        address.show_at_end(end);
        self.refresh();
    }

    /// Opens the panel, or closes it.
    pub fn toggle(&self) -> Result<(), &'static str> {
        if self.close() {
            return Ok(());
        }
        let buttons = self.ivars().buttons.get();
        let button = buttons.filter(|buttons| buttons.look.window().is_some());
        let button = &button.ok_or("nobody is reading")?.look;
        let panel = self.new_panel();
        if self.ivars().automated.get() {
            panel
                .popover
                .setBehavior(NSPopoverBehavior::ApplicationDefined);
            // An automated run starts behind the other windows.
            self.browser().window().orderFrontRegardless();
        }
        self.ivars().panel.replace(Some(panel.clone()));
        self.refresh();
        open_under(&panel.popover, button);
        if let Some(window) = panel.look.window() {
            window.makeFirstResponder(Some(&panel.look));
        }
        Ok(())
    }

    fn close(&self) -> bool {
        let panel = self.ivars().panel.borrow().clone();
        // Not `performClose:`, because an automated run has it open for whoever does not own the keyboard.
        panel.inspect(|panel| panel.popover.close()).is_some()
    }

    fn refresh(&self) {
        let Some(panel) = self.ivars().panel.borrow().clone() else {
            return;
        };
        let style = self.browser().settings().now().reader;
        let look = Look::ALL.iter().position(|look| *look == style.look);
        panel
            .look
            .setSelectedSegment(look.unwrap_or_default() as NSInteger);
        panel
            .letter
            .setSelectedSegment(if style.serif { 0 } else { 1 });
        panel
            .size
            .setStringValue(&NSString::from_str(&format!("{} puntos", style.size)));
    }

    fn new_panel(&self) -> Panel {
        let mtm = self.mtm();
        let choices = |labels: &[&str], action, name: &str| {
            let labels: Vec<_> = labels
                .iter()
                .map(|label| NSString::from_str(label))
                .collect();
            // SAFETY: `ReaderPanel` implements the actions, and lives as long as the app.
            let control = unsafe {
                NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
                    &NSArray::from_retained_slice(&labels),
                    NSSegmentSwitchTracking::SelectOne,
                    Some(self),
                    Some(action),
                    mtm,
                )
            };
            control.setAccessibilityLabel(Some(&NSString::from_str(name)));
            control
        };
        let look = choices(
            &["Sistema", "Claro", "Sepia", "Oscuro"],
            sel!(changeLook:),
            "Colores",
        );
        let letter = choices(&["Con serifa", "Sin serifa"], sel!(changeLetter:), "Letra");
        let steps = choices(&["A−", "A+"], sel!(changeSize:), "Tamaño de la letra");
        steps.setTrackingMode(NSSegmentSwitchTracking::Momentary);
        for (segment, label) in ["Letra más pequeña", "Letra más grande"]
            .into_iter()
            .enumerate()
        {
            steps.setToolTip_forSegment(Some(&NSString::from_str(label)), segment as NSInteger);
        }
        let size = NSTextField::labelWithString(ns_string!(""), mtm);
        size.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let sizes = NSStackView::new(mtm);
        sizes.addArrangedSubview(&steps);
        sizes.addArrangedSubview(&size);

        let label = |text: &str| {
            let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
            label.setAlignment(NSTextAlignment::Right);
            Retained::into_super(Retained::into_super(label))
        };
        let row =
            |name: &str, view: &NSView| NSArray::from_retained_slice(&[label(name), view.retain()]);
        let rows = [
            row("Colores", &look),
            row("Letra", &letter),
            row("Tamaño", &sizes),
        ];
        let grid = NSGridView::gridViewWithViews(&NSArray::from_retained_slice(&rows), mtm);
        grid.setRowSpacing(12.0);
        grid.setColumnSpacing(10.0);
        grid.setRowAlignment(NSGridRowAlignment::FirstBaseline);
        grid.columnAtIndex(0)
            .setXPlacement(NSGridCellPlacement::Trailing);
        grid.setTranslatesAutoresizingMaskIntoConstraints(false);

        // The popover lets through what is behind it, and over a white page nobody could read white text.
        let back = NSBox::new(mtm);
        back.setBoxType(NSBoxType::Custom);
        back.setBorderWidth(0.0);
        back.setContentViewMargins(NSSize::ZERO);
        back.setFillColor(&NSColor::windowBackgroundColor());
        back.addSubview(&grid);
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
            grid.topAnchor()
                .constraintEqualToAnchor_constant(&back.topAnchor(), MARGIN),
            grid.leadingAnchor()
                .constraintEqualToAnchor_constant(&back.leadingAnchor(), MARGIN),
        ]));
        let controller = NSViewController::new(mtm);
        controller.setView(&back);
        let popover = NSPopover::new(mtm);
        popover.setContentViewController(Some(&controller));
        popover.setBehavior(NSPopoverBehavior::Transient);
        popover.setDelegate(Some(ProtocolObject::from_ref(self)));
        let fits = grid.fittingSize();
        popover.setContentSize(NSSize::new(
            fits.width + 2.0 * MARGIN,
            fits.height + 2.0 * MARGIN,
        ));
        Panel {
            popover,
            look,
            letter,
            size,
        }
    }
}

fn dress(button: &BarButton, symbol: &str, label: &str) {
    let label = NSString::from_str(label);
    if button.toolTip().as_ref() == Some(&label) {
        return;
    }
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(symbol),
        Some(&label),
    );
    button.dress(image.as_deref(), &label);
}
