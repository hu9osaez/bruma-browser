//! How a page of Bruma is laid out: its title and its tools on top, and what it has in a column below.

use crate::ui::theme;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;

pub const WIDTH: f64 = 760.0;
/// How much a page insists on a size that it can do without. Over 500 the window would grow for it, and no person could
/// make it smaller.
pub const WISH: f32 = 480.0;
pub const MARGIN: f64 = 32.0;
const HEADER: f64 = 44.0;
const ROW: f64 = 44.0;
/// Inside a card, at both sides.
pub const INSET: f64 = 16.0;

define_class!(
    /// What is under everything else in a page. No click goes through it to the page of the web.
    // SAFETY: NSBox has no subclassing requirements, and `Ground` does not implement `Drop`.
    #[unsafe(super(NSBox))]
    #[thread_kind = MainThreadOnly]
    pub struct Ground;

    impl Ground {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {}

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _event: &NSEvent) {}

        #[unsafe(method(resetCursorRects))]
        fn arrow(&self) {
            self.addCursorRect_cursor(self.bounds(), &NSCursor::arrowCursor());
        }
    }
);

impl Ground {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> =
            unsafe { msg_send![Self::alloc(mtm), initWithFrame: NSRect::ZERO] };
        this.fill();
        this
    }

    /// As big as the page, with its color.
    pub fn fill(&self) {
        theme::fill(self, theme::PAPER);
        self.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
    }
}

/// The box that `view` was put in, which holds it inside a view of its own.
pub fn box_around(view: &NSView) -> Option<Retained<NSBox>> {
    // SAFETY: a view keeps no more than its place in the window, and nobody moves it meanwhile.
    let holder = unsafe { view.superview() }?;
    match holder.downcast::<NSBox>() {
        Ok(own) => Some(own),
        // SAFETY: as above.
        Err(inner) => unsafe { inner.superview() }?.downcast().ok(),
    }
}

/// The view under everything in a popover. A popover lets through what is behind it, and over a white page nobody could
/// read white text.
pub fn popover_background(mtm: MainThreadMarker) -> Retained<NSBox> {
    theme::filled(theme::PAPER, 0.0, mtm)
}

define_class!(
    /// Its content starts at the top.
    // SAFETY: NSView has no subclassing requirements, and `Flipped` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    pub struct Flipped;

    impl Flipped {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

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

pub struct Layout {
    ground: Retained<Ground>,
    column: Retained<NSStackView>,
}

impl Layout {
    /// `tools` are at the end of the row with the title. What `set` puts below scrolls.
    pub fn new(title: &str, tools: &[&NSView], mtm: MainThreadMarker) -> Self {
        let column = column(12.0, mtm);
        // SAFETY: the signature of NSView's designated initializer.
        let inside: Retained<Flipped> =
            unsafe { msg_send![Flipped::alloc(mtm), initWithFrame: NSRect::ZERO] };
        inside.setTranslatesAutoresizingMaskIntoConstraints(false);
        inside.addSubview(&column);
        let scroll = NSScrollView::new(mtm);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDrawsBackground(false);
        scroll.setDocumentView(Some(&inside));
        let clip = scroll.contentView();
        activate(&[
            inside
                .topAnchor()
                .constraintEqualToAnchor(&clip.topAnchor()),
            inside
                .leadingAnchor()
                .constraintEqualToAnchor(&clip.leadingAnchor()),
            inside
                .widthAnchor()
                .constraintEqualToAnchor(&clip.widthAnchor()),
            column
                .topAnchor()
                .constraintEqualToAnchor_constant(&inside.topAnchor(), 8.0),
            column
                .bottomAnchor()
                .constraintEqualToAnchor_constant(&inside.bottomAnchor(), -MARGIN),
        ]);
        center(&column, &inside);
        Self {
            ground: Self::around(title, tools, &scroll, mtm),
            column,
        }
    }

    /// For a list that scrolls on its own and only makes the rows that are in sight.
    pub fn with_list(
        title: &str,
        tools: &[&NSView],
        list: &NSScrollView,
        mtm: MainThreadMarker,
    ) -> Retained<Ground> {
        Self::around(title, tools, list, mtm)
    }

    fn around(
        title: &str,
        tools: &[&NSView],
        below: &NSScrollView,
        mtm: MainThreadMarker,
    ) -> Retained<Ground> {
        let ground = Ground::new(mtm);
        let name = label(title, &theme::bold(theme::TITLE), mtm);
        let header = NSStackView::new(mtm);
        header.setSpacing(8.0);
        header.addView_inGravity(&name, NSStackViewGravity::Leading);
        for tool in tools {
            header.addView_inGravity(tool, NSStackViewGravity::Trailing);
        }
        for view in [&*header as &NSView, below] {
            view.setTranslatesAutoresizingMaskIntoConstraints(false);
            ground.addSubview(view);
        }
        activate(&[
            header
                .topAnchor()
                .constraintEqualToAnchor_constant(&ground.topAnchor(), MARGIN),
            header.heightAnchor().constraintEqualToConstant(HEADER),
            below
                .topAnchor()
                .constraintEqualToAnchor_constant(&header.bottomAnchor(), 8.0),
            below
                .bottomAnchor()
                .constraintEqualToAnchor(&ground.bottomAnchor()),
            below
                .leadingAnchor()
                .constraintEqualToAnchor(&ground.leadingAnchor()),
            below
                .trailingAnchor()
                .constraintEqualToAnchor(&ground.trailingAnchor()),
        ]);
        // A scroller that is always there takes its place from the side.
        center(&header, &below.contentView());
        ground
    }

    pub fn view(&self) -> &Ground {
        &self.ground
    }

    /// Takes the place of what the column had. Each view is as wide as it.
    pub fn set(&self, views: &[&NSView]) {
        for old in self.column.arrangedSubviews() {
            old.removeFromSuperview();
        }
        for view in views {
            self.column.addArrangedSubview(view);
            let width = self.column.widthAnchor();
            activate(&[view.widthAnchor().constraintEqualToAnchor(&width)]);
        }
    }
}

/// In the middle of `ground`, as wide as the column when there is room for it.
pub fn center(view: &NSView, ground: &NSView) {
    let width = view.widthAnchor().constraintEqualToConstant(WIDTH);
    width.setPriority(WISH);
    activate(&[
        width,
        view.widthAnchor()
            .constraintLessThanOrEqualToAnchor_constant(&ground.widthAnchor(), -2.0 * MARGIN),
        view.centerXAnchor()
            .constraintEqualToAnchor(&ground.centerXAnchor()),
    ]);
}

/// `content` in the middle of the page, `width` wide when there is room for it. It scrolls when the page is not as tall.
pub fn middle(content: &NSView, width: f64, mtm: MainThreadMarker) -> Retained<NSScrollView> {
    // SAFETY: the signature of NSView's designated initializer.
    let inside: Retained<Flipped> =
        unsafe { msg_send![Flipped::alloc(mtm), initWithFrame: NSRect::ZERO] };
    inside.setTranslatesAutoresizingMaskIntoConstraints(false);
    inside.addSubview(content);
    let scroll = NSScrollView::new(mtm);
    // Its bar would take a column of the page, which would not be in the middle any more.
    scroll.setHasVerticalScroller(false);
    scroll.setDrawsBackground(false);
    scroll.setDocumentView(Some(&inside));
    let clip = scroll.contentView();
    let own = content.widthAnchor().constraintEqualToConstant(width);
    own.setPriority(WISH);
    activate(&[
        own,
        content
            .widthAnchor()
            .constraintLessThanOrEqualToAnchor_constant(&inside.widthAnchor(), -2.0 * MARGIN),
        content
            .centerXAnchor()
            .constraintEqualToAnchor(&inside.centerXAnchor()),
        content
            .centerYAnchor()
            .constraintEqualToAnchor(&inside.centerYAnchor()),
        content
            .topAnchor()
            .constraintGreaterThanOrEqualToAnchor_constant(&inside.topAnchor(), 2.0 * MARGIN),
        inside
            .topAnchor()
            .constraintEqualToAnchor(&clip.topAnchor()),
        inside
            .leadingAnchor()
            .constraintEqualToAnchor(&clip.leadingAnchor()),
        inside
            .widthAnchor()
            .constraintEqualToAnchor(&clip.widthAnchor()),
        inside
            .heightAnchor()
            .constraintGreaterThanOrEqualToAnchor(&clip.heightAnchor()),
    ]);
    scroll
}

pub fn activate(constraints: &[Retained<NSLayoutConstraint>]) {
    NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(constraints));
}

/// One view under the other, all from the same side.
pub fn column(spacing: f64, mtm: MainThreadMarker) -> Retained<NSStackView> {
    let column = NSStackView::new(mtm);
    column.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    column.setAlignment(NSLayoutAttribute::Leading);
    column.setSpacing(spacing);
    column.setTranslatesAutoresizingMaskIntoConstraints(false);
    column
}

/// One line, which ends with an ellipsis where it does not fit.
pub fn label(text: &str, font: &NSFont, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = theme::label(&NSString::from_str(text), mtm);
    label.setFont(Some(font));
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    label.setContentCompressionResistancePriority_forOrientation(
        NSLayoutPriorityDefaultLow,
        NSLayoutConstraintOrientation::Horizontal,
    );
    label
}

/// Text that goes on in the next line.
pub fn note(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let note = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    note.setSelectable(false);
    note.setTextColor(Some(&theme::second()));
    note.setContentCompressionResistancePriority_forOrientation(
        NSLayoutPriorityDefaultLow,
        NSLayoutConstraintOrientation::Horizontal,
    );
    note
}

pub fn small(note: &NSTextField) {
    note.setFont(Some(&NSFont::systemFontOfSize(theme::NOTE)));
}

/// The name of a group of cards.
pub fn heading(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let size = NSFont::systemFontSize();
    label(text, &theme::bold(size), mtm)
}

/// `mark` goes before the name, and `tools` after it.
pub fn row(
    mark: Option<&NSView>,
    name: &str,
    detail: &str,
    tools: &[&NSView],
    mtm: MainThreadMarker,
) -> Retained<NSStackView> {
    let size = NSFont::systemFontSize();
    let texts = column(1.0, mtm);
    texts.addArrangedSubview(&label(name, &NSFont::systemFontOfSize(size), mtm));
    if !detail.is_empty() {
        let detail = label(detail, &NSFont::systemFontOfSize(size - 2.0), mtm);
        detail.setTextColor(Some(&theme::second()));
        texts.addArrangedSubview(&detail);
    }
    let first: Vec<&NSView> = mark.into_iter().chain([&**texts as &NSView]).collect();
    line(&first, tools, mtm)
}

/// A row with whatever a page wants in it: `first` from the start, and `tools` at the end.
pub fn line(first: &[&NSView], tools: &[&NSView], mtm: MainThreadMarker) -> Retained<NSStackView> {
    let row = NSStackView::new(mtm);
    row.setSpacing(10.0);
    row.setEdgeInsets(NSEdgeInsets {
        top: 6.0,
        left: INSET,
        bottom: 6.0,
        right: INSET,
    });
    for view in first {
        row.addView_inGravity(view, NSStackViewGravity::Leading);
    }
    for tool in tools {
        row.addView_inGravity(tool, NSStackViewGravity::Trailing);
    }
    activate(&[row
        .heightAnchor()
        .constraintGreaterThanOrEqualToConstant(ROW)]);
    row
}

/// A box with round corners around `rows`, and a line between them.
pub fn card(rows: &[&NSView], mtm: MainThreadMarker) -> Retained<NSBox> {
    let card = theme::filled(theme::CARD, theme::CARD_RADIUS, mtm);
    card.setBorderWidth(1.0);
    card.setBorderColor(&theme::rim(theme::CARD));
    let inside = column(0.0, mtm);
    card.addSubview(&inside);
    activate(&[
        inside
            .topAnchor()
            .constraintEqualToAnchor(&card.topAnchor()),
        inside
            .bottomAnchor()
            .constraintEqualToAnchor(&card.bottomAnchor()),
        inside
            .leadingAnchor()
            .constraintEqualToAnchor(&card.leadingAnchor()),
        inside
            .trailingAnchor()
            .constraintEqualToAnchor(&card.trailingAnchor()),
    ]);
    for (index, row) in rows.iter().enumerate() {
        if index > 0 {
            let line = theme::tall_line(mtm);
            inside.addArrangedSubview(&line);
            activate(&[line
                .widthAnchor()
                .constraintEqualToAnchor(&inside.widthAnchor())]);
        }
        inside.addArrangedSubview(row);
        activate(&[row
            .widthAnchor()
            .constraintEqualToAnchor(&inside.widthAnchor())]);
    }
    card
}
