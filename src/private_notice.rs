//! What an empty private tab says: what goes away with the private tabs, and what does not.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;

/// Of the mark of a private tab, wherever it is.
pub const SYMBOL: &str = "sunglasses.fill";
const WIDTH: f64 = 440.0;
const PARTS: [(&str, &str); 3] = [
    (
        "Se borra al cerrar la última pestaña privada",
        "Las cookies, los datos de los sitios, los ajustes que cambies para un sitio y la lista de descargas. Lo que visitas no entra en el historial y estas pestañas no se pueden reabrir.",
    ),
    (
        "Se queda",
        "Los archivos que descargues. Tu red y los sitios que visitas pueden ver lo que haces.",
    ),
    (
        "Funciona distinto",
        "Las extensiones no actúan aquí. El bloqueo de anuncios sí.",
    ),
];

define_class!(
    /// Covers the page, which is white or black while it is empty.
    // SAFETY: NSBox has no subclassing requirements, and `PrivateNotice` does not implement `Drop`.
    #[unsafe(super(NSBox))]
    #[thread_kind = MainThreadOnly]
    pub struct PrivateNotice;
);

impl PrivateNotice {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> =
            unsafe { msg_send![Self::alloc(mtm), initWithFrame: NSRect::ZERO] };
        this.setBoxType(NSBoxType::Custom);
        this.setBorderWidth(0.0);
        this.setContentViewMargins(NSSize::ZERO);
        this.setFillColor(&NSColor::windowBackgroundColor());
        this.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );

        let content = NSStackView::new(mtm);
        content.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        content.setAlignment(NSLayoutAttribute::Leading);
        content.setSpacing(4.0);
        if let Some(image) = symbol(34.0) {
            let image = NSImageView::imageViewWithImage(&image, mtm);
            content.addArrangedSubview(&image);
            content.setCustomSpacing_afterView(12.0, &image);
        }
        let title = text("Pestaña privada", &NSFont::boldSystemFontOfSize(22.0), mtm);
        content.addArrangedSubview(&title);
        content.setCustomSpacing_afterView(18.0, &title);
        let size = NSFont::systemFontSize();
        for (name, detail) in PARTS {
            let name = text(name, &NSFont::boldSystemFontOfSize(size), mtm);
            let detail = text(detail, &NSFont::systemFontOfSize(size), mtm);
            detail.setTextColor(Some(&NSColor::secondaryLabelColor()));
            content.addArrangedSubview(&name);
            content.addArrangedSubview(&detail);
            content.setCustomSpacing_afterView(16.0, &detail);
        }

        content.setTranslatesAutoresizingMaskIntoConstraints(false);
        this.addSubview(&content);
        let width = content.widthAnchor().constraintEqualToConstant(WIDTH);
        // A narrow window has less room than that.
        width.setPriority(NSLayoutPriorityDefaultHigh);
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
            width,
            content
                .widthAnchor()
                .constraintLessThanOrEqualToAnchor_constant(&this.widthAnchor(), -48.0),
            content
                .centerXAnchor()
                .constraintEqualToAnchor(&this.centerXAnchor()),
            content
                .centerYAnchor()
                .constraintEqualToAnchor(&this.centerYAnchor()),
        ]));
        this
    }

    /// Over `page`, and as big as it.
    pub fn cover(&self, page: &NSView) {
        if unsafe { self.superview() }.is_none_or(|own| *own != *page) {
            self.setFrame(page.bounds());
            page.addSubview(self);
        }
    }

    pub fn remove(&self) {
        self.removeFromSuperview();
    }
}

fn text(text: &str, font: &NSFont, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    label.setFont(Some(font));
    label.setPreferredMaxLayoutWidth(WIDTH);
    label
}

/// The mark of a private tab. No normal tab has anything with this color, whatever the accent of the system is.
/// It is in the image because a toolbar paints the ones without color as it likes.
pub fn symbol(points: f64) -> Option<Retained<NSImage>> {
    let name = NSString::from_str(SYMBOL);
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&name, None)?;
    // SAFETY: the weight is a constant of AppKit.
    let weight = unsafe { NSFontWeightMedium };
    let size = NSImageSymbolConfiguration::configurationWithPointSize_weight(points, weight);
    let color = NSColor::systemIndigoColor();
    let color = NSImageSymbolConfiguration::configurationWithHierarchicalColor(&color);
    image.imageWithSymbolConfiguration(&size.configurationByApplyingConfiguration(&color))
}
