//! The panel under the shield, with what Bruma does for the site in front. Its switches are commands of the browser.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::lasting::Privacy;
use bruma_core::sites::Rule;
use bruma_core::sites::quirks;

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::sites::blocker::Status;
use crate::sites::rules::{is_on, title};
use crate::ui::button::{HandButton, HandSwitch};
use crate::window::bar::{closes_with, open_under};

const WIDTH: f64 = 320.0;
const MARGIN: f64 = 16.0;
/// What a switch and the space before it take of a line.
const SWITCH: f64 = 56.0;

pub struct Ivars {
    browser: Retained<Browser>,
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
    switch: Retained<HandSwitch>,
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
    pub fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        let line = |_| Line {
            detail: small_text(WIDTH - 2.0 * MARGIN - SWITCH, mtm),
            switch: HandSwitch::empty(mtm),
        };
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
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
            let name = NSString::from_str(&title(rule));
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
        let all = HandButton::link(&t!("sites.all"), self, sel!(showAll:), mtm);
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
        iv.popover.setBehavior(closes_with(self.browser()));
    }

    /// As wide as the panel.
    fn add(&self, view: &NSView) {
        let content = &self.ivars().content;
        content.addArrangedSubview(view);
        view.widthAnchor()
            .constraintEqualToConstant(WIDTH - 2.0 * MARGIN)
            .setActive(true);
    }

    fn browser(&self) -> &Browser {
        &self.ivars().browser
    }

    /// Opens the panel under `button`, or closes it.
    pub fn close(&self) {
        self.ivars().popover.close();
    }

    pub fn toggle(&self, button: &NSView) {
        let iv = self.ivars();
        if iv.popover.isShown() {
            // SAFETY: the popover takes any sender.
            return unsafe { iv.popover.performClose(None) };
        }
        if self.browser().is_automated() {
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
        let name = site.clone().unwrap_or_else(|_| t!("sites.none").into());
        iv.site.setStringValue(&NSString::from_str(&name));
        let privacy = browser.privacy_of(&page);
        let reason = match &site {
            Err(reason) => t!(*reason),
            Ok(_) if privacy == Privacy::Private => t!("sites.private_detail"),
            Ok(_) => "".into(),
        };
        show(&iv.reason, &reason);
        for (line, rule) in iv.lines.iter().zip(Rule::SWITCHES) {
            let waits = rule == Rule::ShowsAds && is_preparing;
            let on = site.as_ref().is_ok_and(|site| {
                !waits && browser.with_sites(privacy, |sites| is_on(sites, site, rule))
            });
            line.switch.setState(state(on));
            line.switch.setEnabled(site.is_ok() && !waits);
            let quirk = site.as_deref().ok().and_then(quirks::of);
            let detail = match (rule, quirk) {
                (Rule::ShowsAds, _) if waits => t!("sites.preparing"),
                (Rule::ShowsAds, _) => "".into(),
                (Rule::StaysAwake, _) => t!("sites.keep_awake_detail"),
                (Rule::OpensWindows, _) => t!("sites.allow_windows_detail"),
                (_, Some(quirk)) => quirk.reason(),
                (_, None) => t!("sites.as_chrome_detail"),
            };
            show(&line.detail, &detail);
            line.switch
                .setAccessibilityHelp(Some(&NSString::from_str(&detail)));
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
