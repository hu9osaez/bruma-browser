//! How a download looks, in the small list of the bar and in its page: the icon of the file, its name, how it is, and what
//! can be done with it.

use std::mem;

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::downloads::{left, size};

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::downloads::{Download, Reason, State};
use crate::ui::button::HandButton;
use crate::ui::layout::{activate, column, label};
use crate::ui::list::Parts;
use crate::ui::theme;

const ICON_SIZE: f64 = 32.0;
const BAR_HEIGHT: f64 = 6.0;

define_class!(
    /// What the buttons of the rows do. The tag of a button is the number of its download.
    // SAFETY: NSObject has no subclassing requirements, and `Hands` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Retained<Browser>]
    pub struct Hands;

    unsafe impl NSObjectProtocol for Hands {}

    impl Hands {
        #[unsafe(method(cancel:))]
        fn cancel(&self, button: &NSButton) {
            self.run(Command::CancelDownload(button.tag() as usize));
        }

        #[unsafe(method(resume:))]
        fn resume(&self, button: &NSButton) {
            self.run(Command::ResumeDownload(button.tag() as usize));
        }

        #[unsafe(method(reveal:))]
        fn reveal(&self, button: &NSButton) {
            self.run(Command::RevealDownload(button.tag() as usize));
        }

        #[unsafe(method(forget:))]
        fn forget(&self, button: &NSButton) {
            self.run(Command::ForgetDownload(button.tag() as usize));
        }
    }
);

impl Hands {
    pub fn new(browser: &Browser) -> Retained<Self> {
        let this = Self::alloc(browser.mtm()).set_ivars(browser.retain());
        // SAFETY: the signature of NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }

    fn run(&self, command: Command) {
        self.ivars().run_from_window(command);
    }

    fn button(
        &self,
        symbol: &str,
        title: &str,
        action: Sel,
        one: &Download,
    ) -> Retained<HandButton> {
        let button = HandButton::symbol(symbol, title, self, action, self.mtm());
        let spoken = format!("{title}: {}", one.name);
        button.setAccessibilityLabel(Some(&NSString::from_str(&spoken)));
        button.setTag(one.id as NSInteger);
        button
    }

    /// The row of `one`. With `is_whole` it has all that the page shows, and without it what fits under a button.
    /// Whoever puts the row in a view keeps the parts to call `update` with them.
    pub fn row(&self, one: &Download, is_whole: bool) -> (Retained<NSStackView>, Parts) {
        let mtm = self.mtm();
        let icon = NSImageView::new(mtm);
        icon.setImage(Some(&icon_of(&one.name)));
        for side in [icon.widthAnchor(), icon.heightAnchor()] {
            side.constraintEqualToConstant(ICON_SIZE).setActive(true);
        }

        let name = label(
            &one.name,
            &NSFont::systemFontOfSize(NSFont::systemFontSize()),
            mtm,
        );
        // The end says what kind of file it is.
        name.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        name.setToolTip(Some(&NSString::from_str(&one.name)));
        // SAFETY: AppKit defines the weight.
        let digits = NSFont::monospacedDigitSystemFontOfSize_weight(theme::NOTE, unsafe {
            NSFontWeightRegular
        });
        let line = label("", &digits, mtm);
        let color = if has_failed(one) {
            theme::danger()
        } else {
            theme::second()
        };
        line.setTextColor(Some(&color));
        let text = column(3.0, mtm);
        text.addArrangedSubview(&name);
        let has_bar = is_whole && has_bar(one);
        let bar = has_bar.then(|| {
            let bar = NSProgressIndicator::new(mtm);
            bar.setStyle(NSProgressIndicatorStyle::Bar);
            bar.setControlSize(NSControlSize::Small);
            bar.setIndeterminate(false);
            bar.setMaxValue(1.0);
            text.addArrangedSubview(&bar);
            text.setCustomSpacing_afterView(6.0, &name);
            text.setCustomSpacing_afterView(5.0, &bar);
            activate(&[
                bar.widthAnchor()
                    .constraintEqualToAnchor(&text.widthAnchor()),
                bar.heightAnchor().constraintEqualToConstant(BAR_HEIGHT),
            ]);
            bar
        });
        text.addArrangedSubview(&line);

        let row = NSStackView::new(mtm);
        row.setSpacing(10.0);
        row.addView_inGravity(&icon, NSStackViewGravity::Leading);
        row.addView_inGravity(&text, NSStackViewGravity::Leading);
        if has_bar {
            // As long as the row, up to its buttons.
            text.setHuggingPriority_forOrientation(1.0, NSLayoutConstraintOrientation::Horizontal);
            row.setDistribution(NSStackViewDistribution::Fill);
        }
        let main = match &one.state {
            State::Running(..) => Some(("xmark.circle", &t!("common.cancel"), sel!(cancel:))),
            State::Done if one.is_there() => {
                Some(("magnifyingglass", &t!("downloads.reveal"), sel!(reveal:)))
            }
            State::Stopped(_, Some(_)) => {
                Some(("arrow.clockwise", &t!("downloads.resume"), sel!(resume:)))
            }
            State::Stopped(_, None) if one.can_go_on() => {
                Some(("arrow.clockwise", &t!("downloads.retry"), sel!(resume:)))
            }
            _ => None,
        };
        if let Some((symbol, title, action)) = main {
            let button = self.button(symbol, title, action, one);
            row.addView_inGravity(&button, NSStackViewGravity::Trailing);
        }
        let mut quiet = Vec::new();
        if is_whole && one.is_over() {
            let button = self.button("xmark", &t!("downloads.forget"), sel!(forget:), one);
            row.addView_inGravity(&button, NSStackViewGravity::Trailing);
            quiet.push(button);
        }
        let is_lost = matches!(one.state, State::Done) && !one.is_there();
        if is_lost {
            icon.setAlphaValue(0.5);
            name.setTextColor(Some(&theme::second()));
        }
        let parts = Parts {
            texts: vec![name, line],
            icon: Some(icon),
            bar,
            quiet,
            check: None,
            ..Parts::default()
        };
        update(&parts, one);
        (row, parts)
    }
}

fn has_failed(one: &Download) -> bool {
    matches!(one.state, State::Stopped(Reason::Failed(_), _))
}

/// Without a total nobody knows how far it is, and the line says what arrived.
pub fn has_bar(one: &Download) -> bool {
    one.is_running() && one.total().is_some()
}

/// Puts in a cell what changes while the download runs.
pub fn update(parts: &Parts, one: &Download) {
    if let [_, line] = &parts.texts[..] {
        let text = describe(one);
        let text = if has_failed(one) {
            theme::mistake(&text)
        } else {
            NSString::from_str(&text)
        };
        line.setStringValue(&text);
        // The end of a site says whose it is.
        let is_done = matches!(one.state, State::Done);
        line.setLineBreakMode(match is_done {
            true => NSLineBreakMode::ByTruncatingMiddle,
            false => NSLineBreakMode::ByTruncatingTail,
        });
        line.setToolTip(is_done.then_some(&text));
    }
    if let (Some(bar), Some(total)) = (&parts.bar, one.total()) {
        bar.setDoubleValue(one.received() as f64 / total as f64);
    }
}

/// Whether a press on its row opens its file.
pub fn can_open(one: &Download) -> bool {
    matches!(one.state, State::Done) && one.is_there()
}

/// Whether `one` still looks like the row that somebody made for `other`, once it is updated.
pub fn is_same_row(one: &Download, other: &Download) -> bool {
    let kind = |one: &Download| {
        (
            one.id,
            mem::discriminant(&one.state),
            one.can_go_on(),
            has_bar(one),
        )
    };
    kind(one) == kind(other) && one.name == other.name
}

#[expect(
    deprecated,
    reason = "the new way needs another framework to say the same"
)]
fn icon_of(name: &str) -> Retained<NSImage> {
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    NSWorkspace::sharedWorkspace().iconForFileType(&NSString::from_str(extension))
}

fn part_of(received: &str, total: u64) -> String {
    t!("downloads.part", received = received, total = size(total)).into()
}

/// The line under the name.
pub fn describe(one: &Download) -> String {
    match &one.state {
        State::Stopped(Reason::Cancelled, _) => t!("downloads.cancelled").into(),
        State::Stopped(Reason::Failed(reason), _) => reason.text(),
        State::Done if !one.is_there() => t!("downloads.gone").into(),
        State::Done => match one.site() {
            Some(site) => format!("{} · {site}", size(one.received())),
            None => size(one.received()),
        },
        _ if one.path.is_none() => t!("downloads.connecting").into(),
        _ => {
            let received = size(one.received());
            match (one.total(), one.time_left()) {
                (Some(total), Some(time)) => {
                    format!("{} · {}", part_of(&received, total), left(time))
                }
                (Some(total), None) => part_of(&received, total),
                (None, _) => received,
            }
        }
    }
}
