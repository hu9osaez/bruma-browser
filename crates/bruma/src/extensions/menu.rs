//! The button with all the extensions, and the panel that it opens. It exists while there is one installed.

use std::cell::OnceCell;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_extensions::package::Id;

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::extensions::DEFAULT_ICON;
use crate::ui::button::HandButton;
use crate::ui::layout::{activate, column, note};
use crate::window::bar::{BarButton, closes_with, open_under};

const WIDTH: f64 = 300.0;
const MARGIN: f64 = 8.0;
const ROW: f64 = 30.0;
const ICON: NSSize = NSSize::new(18.0, 18.0);
/// Between an icon and the name.
const ROOM: f64 = 8.0;
const PRIVATE: &str = "Las extensiones no funcionan en las pestañas privadas";
const BADGE_HEIGHT: f64 = 15.0;

pub struct Ivars {
    browser: Retained<Browser>,
    button: Retained<BarButton>,
    /// Made when somebody opens it.
    panel: OnceCell<Panel>,
}

struct Panel {
    popover: Retained<NSPopover>,
    content: Retained<NSStackView>,
}

/// An extension in the panel.
pub struct Row {
    pub id: Id,
    pub name: String,
    pub icon: Option<Retained<NSImage>>,
    pub badge: String,
    pub is_pinned: bool,
    /// Whether it can be pressed for the tab in front.
    pub is_enabled: bool,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `ExtensionsMenu` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct ExtensionsMenu;

    impl ExtensionsMenu {
        #[unsafe(method(open:))]
        fn open(&self, _sender: &AnyObject) {
            self.run(Command::ShowExtensions);
        }

        #[unsafe(method(press:))]
        fn press(&self, button: &NSButton) {
            if let Some(id) = id_of(button) {
                self.close_at_once();
                self.run(Command::PressExtension(id));
            }
        }

        #[unsafe(method(pin:))]
        fn pin(&self, button: &NSButton) {
            if let Some(id) = id_of(button) {
                self.run(Command::PinExtension(id));
            }
        }

        #[unsafe(method(manage:))]
        fn manage(&self, _sender: &AnyObject) {
            self.close_at_once();
            self.run(Command::ManageExtensions);
        }
    }
);

impl ExtensionsMenu {
    pub fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            button: BarButton::new(None, sel!(open:), mtm),
            panel: OnceCell::new(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: `ExtensionsMenu` implements the action, and lives as long as the app.
        unsafe { this.ivars().button.setTarget(Some(&this)) };
        this
    }

    pub fn button(&self) -> &Retained<BarButton> {
        &self.ivars().button
    }

    /// What the panel shows, while it is open.
    pub fn content(&self) -> Option<&NSView> {
        let panel = self.open_panel()?;
        Some(&panel.content)
    }

    fn open_panel(&self) -> Option<&Panel> {
        let panel = self.ivars().panel.get();
        panel.filter(|panel| panel.popover.isShown())
    }

    /// Opens the panel, or closes it.
    pub fn toggle(&self, rows: Vec<Row>, is_private: bool) {
        if let Some(panel) = self.open_panel() {
            // SAFETY: the popover takes any sender.
            return unsafe { panel.popover.performClose(None) };
        }
        let browser = &self.ivars().browser;
        if browser.is_automated() {
            browser.window().orderFrontRegardless();
        }
        let panel = self.ivars().panel.get_or_init(|| self.new_panel());
        panel.popover.setAnimates(true);
        self.fill(panel, &rows, is_private);
        open_under(&panel.popover, self.button());
    }

    /// The pop-up of an extension can open in the same place right after.
    pub fn close_at_once(&self) {
        if let Some(panel) = self.open_panel() {
            panel.popover.setAnimates(false);
            panel.popover.close();
        }
    }

    /// Shows how the extensions are for the tab in front.
    pub fn refresh(&self, rows: Vec<Row>, is_private: bool) {
        let button = self.button();
        let name = NSString::from_str(DEFAULT_ICON);
        let icon = NSImage::imageWithSystemSymbolName_accessibilityDescription(&name, None);
        let label = if is_private { PRIVATE } else { "Extensiones" };
        button.dress(icon.as_deref(), &NSString::from_str(label));
        // It still opens the panel, which says it too.
        let color = is_private.then(NSColor::tertiaryLabelColor);
        button.setContentTintColor(color.as_deref());
        if let Some(panel) = self.open_panel() {
            self.fill(panel, &rows, is_private);
        }
    }

    fn new_panel(&self) -> Panel {
        let mtm = self.mtm();
        let content = column(2.0, mtm);
        content.setEdgeInsets(NSEdgeInsets {
            top: MARGIN,
            left: MARGIN,
            bottom: MARGIN,
            right: MARGIN,
        });
        // The popover lets through what is behind it, and over a white page nobody could read white text.
        let back = NSBox::new(mtm);
        back.setBoxType(NSBoxType::Custom);
        back.setBorderWidth(0.0);
        back.setContentViewMargins(NSSize::ZERO);
        back.setFillColor(&NSColor::windowBackgroundColor());
        back.addSubview(&content);
        activate(&[
            content
                .topAnchor()
                .constraintEqualToAnchor(&back.topAnchor()),
            content
                .leadingAnchor()
                .constraintEqualToAnchor(&back.leadingAnchor()),
            content.widthAnchor().constraintEqualToConstant(WIDTH),
        ]);
        let controller = NSViewController::new(mtm);
        controller.setView(&back);
        let popover = NSPopover::new(mtm);
        popover.setContentViewController(Some(&controller));
        popover.setBehavior(closes_with(&self.ivars().browser));
        Panel { popover, content }
    }

    fn fill(&self, panel: &Panel, rows: &[Row], is_private: bool) {
        let mtm = self.mtm();
        for old in panel.content.arrangedSubviews() {
            old.removeFromSuperview();
        }
        let says = if is_private {
            Some(PRIVATE)
        } else {
            rows.is_empty()
                .then_some("Todas las extensiones están desactivadas")
        };
        if let Some(says) = says {
            let says = note(says, mtm);
            let holder = NSStackView::new(mtm);
            holder.setEdgeInsets(NSEdgeInsets {
                top: 6.0,
                left: MARGIN,
                bottom: 6.0,
                right: MARGIN,
            });
            holder.addArrangedSubview(&says);
            add(panel, &holder);
        }
        for row in rows {
            add(panel, &self.row(row));
        }
        let line = NSBox::new(mtm);
        line.setBoxType(NSBoxType::Separator);
        add(panel, &line);
        let before = panel.content.arrangedSubviews();
        // The line, and what is above it.
        for index in before.len() - 2..before.len() {
            let view = before.objectAtIndex(index);
            panel.content.setCustomSpacing_afterView(6.0, &view);
        }
        let manage = HandButton::wide("Administrar extensiones", None, self, sel!(manage:), mtm);
        add(panel, &manage);
        panel.content.layoutSubtreeIfNeeded();
        panel.popover.setContentSize(panel.content.fittingSize());
    }

    fn row(&self, row: &Row) -> Retained<NSStackView> {
        let mtm = self.mtm();
        let id = NSString::from_str(row.id.as_str());
        let icon = row.icon.as_deref().map(with_room);
        let open = HandButton::wide(&row.name, icon.as_deref(), self, sel!(press:), mtm);
        open.setEnabled(row.is_enabled);
        let (symbol, label) = if row.is_pinned {
            ("pin.fill", format!("Quitar {} de la barra", row.name))
        } else {
            ("pin", format!("Fijar {} en la barra", row.name))
        };
        let pin = HandButton::symbol(symbol, &label, self, sel!(pin:), mtm);
        let color = if row.is_pinned {
            NSColor::controlAccentColor()
        } else {
            NSColor::secondaryLabelColor()
        };
        pin.setContentTintColor(Some(&color));
        let line = NSStackView::new(mtm);
        line.setSpacing(6.0);
        // The name takes what the rest leaves, so that the pins are one under the other.
        line.setDistribution(NSStackViewDistribution::Fill);
        line.addArrangedSubview(&open);
        if !row.badge.is_empty() {
            line.addArrangedSubview(&badge(&row.badge, mtm));
        }
        line.addArrangedSubview(&pin);
        for button in [&open, &pin] {
            button.setIdentifier(Some(&id));
        }
        activate(&[line.heightAnchor().constraintEqualToConstant(ROW)]);
        line
    }

    fn run(&self, command: Command) {
        self.ivars().browser.run_from_window(command);
    }
}

/// As wide as the panel.
fn add(panel: &Panel, view: &NSView) {
    panel.content.addArrangedSubview(view);
    let width = view.widthAnchor();
    activate(&[width.constraintEqualToConstant(WIDTH - 2.0 * MARGIN)]);
}

/// As the one that the button in the bar has.
fn badge(text: &str, mtm: MainThreadMarker) -> Retained<NSBox> {
    let words = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    // SAFETY: a constant of AppKit.
    let weight = unsafe { NSFontWeightSemibold };
    words.setFont(Some(&NSFont::systemFontOfSize_weight(10.0, weight)));
    words.setTextColor(Some(&NSColor::whiteColor()));
    words.setTranslatesAutoresizingMaskIntoConstraints(false);
    let badge = NSBox::new(mtm);
    badge.setBoxType(NSBoxType::Custom);
    badge.setBorderWidth(0.0);
    badge.setCornerRadius(BADGE_HEIGHT / 2.0);
    badge.setContentViewMargins(NSSize::ZERO);
    badge.setFillColor(&NSColor::systemRedColor());
    badge.addSubview(&words);
    let narrow = badge.widthAnchor().constraintEqualToConstant(0.0);
    narrow.setPriority(NSLayoutPriorityDefaultHigh);
    activate(&[
        badge.heightAnchor().constraintEqualToConstant(BADGE_HEIGHT),
        badge
            .widthAnchor()
            .constraintGreaterThanOrEqualToConstant(BADGE_HEIGHT),
        badge
            .widthAnchor()
            .constraintGreaterThanOrEqualToAnchor_constant(&words.widthAnchor(), 8.0),
        narrow,
        words
            .centerXAnchor()
            .constraintEqualToAnchor(&badge.centerXAnchor()),
        words
            .centerYAnchor()
            .constraintEqualToAnchor(&badge.centerYAnchor()),
    ]);
    badge
}

/// The icon with a space after it, because AppKit puts the name right next to it.
fn with_room(icon: &NSImage) -> Retained<NSImage> {
    let icon = icon.retain();
    let size = NSSize::new(ICON.width + ROOM, ICON.height);
    let is_symbol = icon.isTemplate();
    // A symbol is not a square.
    let own = icon.size();
    let scale = (ICON.width / own.width).min(ICON.height / own.height);
    let own = NSSize::new(own.width * scale, own.height * scale);
    let place = NSPoint::new(
        (ICON.width - own.width) / 2.0,
        (ICON.height - own.height) / 2.0,
    );
    let draw = RcBlock::new(move |_| {
        icon.drawInRect(NSRect::new(place, own));
        Bool::YES
    });
    let image = NSImage::imageWithSize_flipped_drawingHandler(size, false, &draw);
    image.setTemplate(is_symbol);
    image
}

fn id_of(button: &NSButton) -> Option<Id> {
    Id::parse(&button.identifier()?.to_string())
}
