//! The panel under the shield, with what Bruma does for the site in front. Its switches are commands of the browser.

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use crate::bar::open_under;
use crate::blocker::Status;
use crate::browser::Browser;
use crate::command::Command;
use crate::lasting::Privacy;
use crate::quirks;
use crate::site_rules::{is_on, title};
use crate::sites::Rule;

const WIDTH: f64 = 320.0;
const MARGIN: f64 = 16.0;
/// What a switch and the space before it take of a line.
const SWITCH: f64 = 56.0;

pub struct Ivars {
    browser: OnceCell<Retained<Browser>>,
    popover: Retained<NSPopover>,
    content: Retained<NSStackView>,
    site: Retained<NSTextField>,
    /// Why there is no site, or how long the changes last.
    reason: Retained<NSTextField>,
    /// In the order of `Rule::SWITCHES`, which is also the tag of each switch.
    lines: Vec<Line>,
}

struct Line {
    detail: Retained<NSTextField>,
    switch: Retained<NSSwitch>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `SitePanel` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct SitePanel;

    impl SitePanel {
        #[unsafe(method(toggle:))]
        fn toggle_rule(&self, switch: &NSSwitch) {
            let rule = Rule::SWITCHES[switch.tag() as usize];
            self.browser().run_from_window(Command::ToggleRule(rule));
        }

        #[unsafe(method(showAll:))]
        fn show_all(&self, _sender: &AnyObject) {
            self.ivars().popover.close();
            self.browser().run_from_window(Command::ShowSettings);
        }
    }
);

impl SitePanel {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let line = |_| Line {
            detail: small_text(WIDTH - 2.0 * MARGIN - SWITCH, mtm),
            switch: NSSwitch::new(mtm),
        };
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: OnceCell::new(),
            popover: NSPopover::new(mtm),
            content: NSStackView::new(mtm),
            site: NSTextField::labelWithString(ns_string!(""), mtm),
            reason: small_text(WIDTH - 2.0 * MARGIN, mtm),
            lines: Rule::SWITCHES.iter().map(line).collect(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.fill();
        this
    }

    fn fill(&self) {
        let iv = self.ivars();
        let mtm = self.mtm();
        iv.content
            .setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        iv.content.setAlignment(NSLayoutAttribute::Leading);
        iv.content.setSpacing(12.0);
        iv.content.setEdgeInsets(NSEdgeInsets {
            top: MARGIN,
            left: MARGIN,
            bottom: MARGIN,
            right: MARGIN,
        });
        iv.site.setFont(Some(
            &NSFont::boldSystemFontOfSize(NSFont::systemFontSize()),
        ));
        iv.site
            .setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        self.add(&iv.site);
        self.add(&iv.reason);
        for (index, (line, rule)) in iv.lines.iter().zip(Rule::SWITCHES).enumerate() {
            let name = NSString::from_str(title(rule));
            let text = NSStackView::new(mtm);
            text.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
            text.setAlignment(NSLayoutAttribute::Leading);
            text.setSpacing(2.0);
            text.addArrangedSubview(&NSTextField::labelWithString(&name, mtm));
            text.addArrangedSubview(&line.detail);

            line.switch.setControlSize(NSControlSize::Small);
            line.switch.setTag(index as NSInteger);
            line.switch.setAccessibilityLabel(Some(&name));
            // SAFETY: `SitePanel` implements the action, and lives as long as the app.
            unsafe {
                line.switch.setTarget(Some(self));
                line.switch.setAction(Some(sel!(toggle:)));
            }
            let row = NSStackView::new(mtm);
            row.addView_inGravity(&text, NSStackViewGravity::Leading);
            row.addView_inGravity(&line.switch, NSStackViewGravity::Trailing);
            self.add(&row);
        }
        let separator = NSBox::new(mtm);
        separator.setBoxType(NSBoxType::Separator);
        self.add(&separator);
        // SAFETY: as above.
        let all = unsafe {
            NSButton::buttonWithTitle_target_action(
                ns_string!("Todos los sitios…"),
                Some(self),
                Some(sel!(showAll:)),
                mtm,
            )
        };
        all.setBordered(false);
        all.setContentTintColor(Some(&NSColor::linkColor()));
        iv.content.addArrangedSubview(&all);

        // The popover lets through what is behind it, and over a white page nobody could read white text.
        let back = NSBox::new(mtm);
        back.setBoxType(NSBoxType::Custom);
        back.setBorderWidth(0.0);
        back.setContentViewMargins(NSSize::ZERO);
        back.setFillColor(&NSColor::windowBackgroundColor());
        iv.content
            .setTranslatesAutoresizingMaskIntoConstraints(false);
        back.addSubview(&iv.content);
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
            iv.content
                .topAnchor()
                .constraintEqualToAnchor(&back.topAnchor()),
            iv.content
                .leadingAnchor()
                .constraintEqualToAnchor(&back.leadingAnchor()),
            iv.content.widthAnchor().constraintEqualToConstant(WIDTH),
        ]));
        let controller = NSViewController::new(mtm);
        controller.setView(&back);
        iv.popover.setContentViewController(Some(&controller));
        iv.popover.setBehavior(NSPopoverBehavior::Transient);
    }

    /// As wide as the panel.
    fn add(&self, view: &NSView) {
        let content = &self.ivars().content;
        content.addArrangedSubview(view);
        view.widthAnchor()
            .constraintEqualToConstant(WIDTH - 2.0 * MARGIN)
            .setActive(true);
    }

    /// Nobody opens the panel before this. In an automated run other apps do not close it.
    pub fn connect_browser(&self, browser: &Browser, automated: bool) {
        let _ = self.ivars().browser.set(browser.retain());
        if automated {
            let stays = NSPopoverBehavior::ApplicationDefined;
            self.ivars().popover.setBehavior(stays);
        }
    }

    fn browser(&self) -> &Browser {
        self.ivars().browser.get().expect("the browser is open")
    }

    /// Opens the panel under `button`, or closes it.
    pub fn toggle(&self, button: &NSView) {
        let iv = self.ivars();
        if iv.popover.isShown() {
            // SAFETY: the popover takes any sender.
            return unsafe { iv.popover.performClose(None) };
        }
        if iv.popover.behavior() == NSPopoverBehavior::ApplicationDefined {
            // An automated run starts behind the other windows.
            self.browser().window().orderFrontRegardless();
        }
        self.show_site();
        open_under(&iv.popover, button);
        if let Some(window) = iv.content.window() {
            window.makeFirstResponder(Some(&iv.lines[0].switch));
        }
    }

    /// Shows the site that is in front now.
    pub fn refresh(&self) {
        if self.ivars().popover.isShown() {
            self.show_site();
        }
    }

    fn show_site(&self) {
        let iv = self.ivars();
        let browser = self.browser();
        let page = browser.page();
        let site = browser.site_of(&page);
        let is_preparing = browser.blocking(&page) == Status::Preparing;
        let name = site.as_deref().unwrap_or("Sin sitio");
        iv.site.setStringValue(&NSString::from_str(name));
        let privacy = browser.privacy_of(&page);
        let reason = match &site {
            Err(reason) => reason,
            Ok(_) if privacy == Privacy::Private => {
                "Lo que cambies aquí dura hasta que cierres la última pestaña privada."
            }
            Ok(_) => "",
        };
        show(&iv.reason, reason);
        for (line, rule) in iv.lines.iter().zip(Rule::SWITCHES) {
            let waits = rule == Rule::ShowsAds && is_preparing;
            let on = site.as_ref().is_ok_and(|site| {
                !waits && browser.with_sites(privacy, |sites| is_on(sites, site, rule))
            });
            line.switch.setState(state(on));
            line.switch.setEnabled(site.is_ok() && !waits);
            let quirk = site.as_deref().ok().and_then(quirks::of);
            let detail = match (rule, quirk) {
                (Rule::ShowsAds, _) if waits => "Preparando las listas de bloqueo…",
                (Rule::ShowsAds, _) => "",
                (Rule::StaysAwake, _) => "Sus páginas nunca se duermen.",
                (Rule::OpensWindows, _) => "Las que abre sin que hagas nada.",
                (_, Some(quirk)) => quirk.reason,
                (_, None) => "Para sitios que rechazan a Bruma.",
            };
            show(&line.detail, detail);
            line.switch
                .setAccessibilityHelp(Some(&NSString::from_str(detail)));
        }
        iv.content.layoutSubtreeIfNeeded();
        iv.popover.setContentSize(iv.content.fittingSize());
    }
}

pub fn state(on: bool) -> NSControlStateValue {
    if on {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    }
}

/// A text of any number of lines that explains something else.
pub fn small_text(width: f64, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::wrappingLabelWithString(ns_string!(""), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize(
        NSFont::smallSystemFontSize(),
    )));
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    label.setSelectable(false);
    label.setPreferredMaxLayoutWidth(width);
    label
}

/// An empty one takes no place.
fn show(label: &NSTextField, text: &str) {
    label.setStringValue(&NSString::from_str(text));
    label.setHidden(text.is_empty());
}
