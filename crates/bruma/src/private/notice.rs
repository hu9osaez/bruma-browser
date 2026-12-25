//! What an empty private tab says: what goes away with the private tabs, and what does not.

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::*;
use objc2_foundation::*;

use crate::browser::Browser;
use crate::inner::InnerPage;
use crate::start::search_field::SearchField;
use crate::ui::layout::{Ground, activate, column, label, middle, note};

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

/// The page of an empty private tab. It knows nothing of the person: no sites of theirs, no place and no picture.
pub struct PrivatePage {
    view: Retained<Ground>,
    field: Retained<SearchField>,
}

impl PrivatePage {
    pub fn new(browser: &Browser) -> Self {
        let mtm = browser.mtm();
        let content = column(4.0, mtm);
        if let Some(image) = symbol(34.0) {
            let image = NSImageView::imageViewWithImage(&image, mtm);
            content.addArrangedSubview(&image);
            content.setCustomSpacing_afterView(12.0, &image);
        }
        let title = label("Pestaña privada", &NSFont::boldSystemFontOfSize(22.0), mtm);
        content.addArrangedSubview(&title);
        content.setCustomSpacing_afterView(18.0, &title);
        let (field, search) = SearchField::new(browser);
        field.refresh();
        content.addArrangedSubview(&search);
        content.setCustomSpacing_afterView(24.0, &search);
        activate(&[search
            .widthAnchor()
            .constraintEqualToAnchor(&content.widthAnchor())]);
        let size = NSFont::systemFontSize();
        for (name, detail) in PARTS {
            let name = label(name, &NSFont::boldSystemFontOfSize(size), mtm);
            let detail = note(detail, mtm);
            content.addArrangedSubview(&name);
            content.addArrangedSubview(&detail);
            content.setCustomSpacing_afterView(16.0, &detail);
        }
        let scroll = middle(&content, WIDTH, mtm);
        let view = Ground::new(mtm);
        scroll.setFrame(view.bounds());
        scroll.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        view.addSubview(&scroll);
        Self { view, field }
    }
}

impl InnerPage for PrivatePage {
    fn view(&self) -> &NSView {
        &self.view
    }

    fn refresh(&self) {
        self.field.refresh();
    }

    fn search(&self) -> bool {
        self.field.edit();
        true
    }
}

/// The mark of a private tab. No normal tab has anything with this color, whatever the accent of the system is.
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
