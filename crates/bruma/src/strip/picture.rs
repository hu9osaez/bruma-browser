//! What a person sees of the strip of tabs. GPUI paints it, and `Strip` keeps the pointer, the keyboard and VoiceOver.

use std::borrow::Cow;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    AssetSource, Context, Div, FontWeight, Hsla, ImageSource, RenderImage, Result, SharedString,
    Svg, Window, div, ease_in_out, img, px, svg,
};
use objc2_foundation::NSRect;

use bruma_core::address::inner::Inner;
use bruma_core::tabs::{self, GroupId};

use crate::page::site_icon::Icon;
use crate::strip::Key;
use crate::ui::theme::{self, Ink, Sight};

const RADIUS: f32 = theme::RADIUS as f32;
const SMALL_RADIUS: f32 = theme::SMALL_RADIUS as f32;
const RING: f32 = theme::RING as f32;
/// From the edge of a tab to what is in it.
const PADDING: f32 = 8.0;
pub const CHIP_PADDING: f32 = 8.0;
/// How strong the icon of a tab without a page is.
const ASLEEP: f32 = 0.55;
/// The mark of a question.
const MARK: f32 = 8.0;
const MOVEMENT: Duration = Duration::from_millis(150);
const CROSS: &str = "cross";
const PLUS: &str = "plus";
const GLASSES: &str = "glasses";
const GLOBE: &str = "globe";
const CLOCK: &str = "clock";
const ARROW: &str = "arrow";
const PIECE: &str = "piece";
const LOADING: &str = "loading";
const SPEAKER: &str = "speaker";
const SPEAKER_OFF: &str = "speaker-off";
/// The speaker before the favicon.
const SOUND: f32 = 14.0;
const PINNED_SOUND: f32 = 11.0;
const TIGHT_PINNED_SOUND: f32 = 9.0;
const TIGHT_PINNED_ICON: f32 = 12.0;
const PINNED_SOUND_GAP: f32 = 2.0;
const ICON: f32 = 16.0;
const ICON_GAP: f32 = 6.0;
const SOUND_GAP: f32 = 4.0;
const TITLE_BASELINE_PAD: f32 = 1.0;

/// In points, from the left top corner of what has it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl From<NSRect> for Place {
    fn from(NSRect { origin, size }: NSRect) -> Self {
        Self {
            x: origin.x as f32,
            y: origin.y as f32,
            width: size.width as f32,
            height: size.height as f32,
        }
    }
}

impl Place {
    /// On the way to `other`, from 0 to 1.
    fn toward(self, other: Self, way: f32) -> Self {
        let mix = |from: f32, to: f32| from + (to - from) * way;
        Self {
            x: mix(self.x, other.x),
            y: mix(self.y, other.y),
            width: mix(self.width, other.width),
            height: mix(self.height, other.height),
        }
    }

    fn holds<E: Styled>(self, element: E) -> E {
        element
            .absolute()
            .left(px(self.x))
            .top(px(self.y))
            .w(px(self.width))
            .h(px(self.height))
    }
}

/// What is before the title of a tab.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Mark {
    #[default]
    Nothing,
    /// For a site without an icon, or before it arrives.
    Globe,
    Site(Icon),
    Inner(Inner),
}

/// What a tab does with sound.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Sound {
    #[default]
    Quiet,
    /// It is heard.
    Playing,
    /// Nothing of it is heard, whether it plays or not.
    Muted,
}

impl Sound {
    fn drawing(self) -> Option<&'static str> {
        match self {
            Self::Quiet => None,
            Self::Playing => Some(SPEAKER),
            Self::Muted => Some(SPEAKER_OFF),
        }
    }
}

/// What a person does with something that can be pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Touch {
    pub hovered: bool,
    pub pressed: bool,
    /// It has the keyboard.
    pub focused: bool,
}

/// How a tab or a chip looks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Face {
    pub text: SharedString,
    /// `None` for a tab.
    pub color: Option<tabs::Color>,
    pub pinned: bool,
    pub active: bool,
    pub asleep: bool,
    /// With a mark, because its page waits for an answer.
    pub asks: bool,
    /// With a pair of glasses.
    pub private: bool,
    pub mark: Mark,
    pub sound: Sound,
    pub loading: bool,
    pub touch: Touch,
    /// It follows the pointer over the others.
    pub lifted: bool,
    /// Where its close button is.
    pub close: Option<(Place, Touch)>,
}

#[derive(Clone, Debug)]
pub struct Thing {
    pub key: Key,
    pub place: Place,
    pub face: Face,
    /// The pointer has it, so it is there at once.
    pub is_held: bool,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub group: GroupId,
    pub place: Place,
    pub color: tabs::Color,
    pub is_held: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Plus {
    pub place: Place,
    pub touch: Touch,
    pub text: Option<SharedString>,
}

/// What the colors of the strip depend on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Colors {
    pub dark: bool,
    pub sight: Sight,
}

impl Colors {
    fn of(self, ink: Ink) -> Hsla {
        theme::hsla(ink, self.sight, self.dark)
    }

    /// What goes over something that can be pressed.
    fn veil(self, touch: Touch) -> Option<Hsla> {
        let ink = if touch.pressed {
            theme::PRESSED
        } else {
            theme::VEIL
        };
        (touch.hovered || touch.pressed).then(|| self.of(ink))
    }
}

/// All that there is to paint.
#[derive(Clone, Debug, Default)]
pub struct Look {
    /// The part with the tabs. What does not fit there is cut.
    pub lane: Place,
    /// How far the lane is from its start.
    pub scroll: Place,
    /// In its own points, and the last one over the others.
    pub things: Vec<Thing>,
    pub separators: Vec<Place>,
    pub lines: Vec<Line>,
    pub plus: Plus,
    pub colors: Colors,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Scroll,
    Plus,
    Thing(Key),
    Line(GroupId),
}

#[derive(Clone, Copy, Debug)]
struct Motion {
    part: Part,
    from: Place,
    to: Place,
    since: Option<Instant>,
}

impl Motion {
    /// What is already on its way there keeps going.
    fn go(&mut self, to: Place, is_animated: bool, now: Instant) {
        if self.to != to {
            self.from = self.at(now);
            self.to = to;
            self.since = is_animated.then_some(now);
        }
    }

    fn at(&self, now: Instant) -> Place {
        let Some(since) = self.since else {
            return self.to;
        };
        let way = now.duration_since(since).as_secs_f32() / MOVEMENT.as_secs_f32();
        self.from.toward(self.to, ease_in_out(way.min(1.0)))
    }

    fn is_going(&self, now: Instant) -> bool {
        self.since
            .is_some_and(|since| now.duration_since(since) < MOVEMENT)
    }
}

#[derive(Default)]
pub struct Picture {
    look: Look,
    motions: Vec<Motion>,
    /// The ones that GPUI still has and no tab uses.
    old_icons: Vec<Arc<RenderImage>>,
    /// The ones of the last frame.
    painted_icons: Vec<Arc<RenderImage>>,
}

fn icons(look: &Look) -> impl Iterator<Item = Arc<RenderImage>> {
    look.things
        .iter()
        .filter_map(|thing| match &thing.face.mark {
            Mark::Site(icon) => Some(icon.picture.clone()),
            _ => None,
        })
}

impl Picture {
    /// What was already there goes to its new place, and what is new is there at once.
    pub fn show(&mut self, look: Look, is_animated: bool) {
        let now = Instant::now();
        let mut old = std::mem::take(&mut self.motions);
        let mut go = |part: Part, to: Place, is_animated: bool| {
            let own = old.iter().position(|motion| motion.part == part);
            let mut motion = own.map_or(
                Motion {
                    part,
                    from: to,
                    to,
                    since: None,
                },
                |own| old.swap_remove(own),
            );
            motion.go(to, is_animated, now);
            self.motions.push(motion);
        };
        go(Part::Scroll, look.scroll, is_animated);
        go(Part::Plus, look.plus.place, is_animated);
        for thing in &look.things {
            go(
                Part::Thing(thing.key),
                thing.place,
                is_animated && !thing.is_held,
            );
        }
        for line in &look.lines {
            go(
                Part::Line(line.group),
                line.place,
                is_animated && !line.is_held,
            );
        }
        let used: Vec<_> = icons(&look).collect();
        // Nothing empties the list while nobody sees the strip, and GPUI has nothing of an icon that it never painted.
        for old in icons(&self.look) {
            let is_painted = self.painted_icons.contains(&old);
            if is_painted && !used.contains(&old) && !self.old_icons.contains(&old) {
                self.old_icons.push(old);
            }
        }
        self.look = look;
    }

    pub fn is_moving(&self) -> bool {
        let now = Instant::now();
        self.motions.iter().any(|motion| motion.is_going(now))
    }

    fn place(&self, part: Part, now: Instant) -> Place {
        let own = self.motions.iter().find(|motion| motion.part == part);
        own.map(|motion| motion.at(now)).unwrap_or_default()
    }
}

impl Render for Picture {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        for icon in self.old_icons.drain(..) {
            // It only fails for one that GPUI never had.
            let _ = window.drop_image(icon);
        }
        self.painted_icons = icons(&self.look).collect();
        let moving = self.is_moving();
        if moving {
            window.request_animation_frame();
        }
        let Look {
            lane,
            things,
            separators,
            lines,
            plus,
            colors,
            ..
        } = &self.look;
        let scroll = self.place(Part::Scroll, now);
        let visible = |mut place: Place| {
            place.x -= scroll.x;
            place.y -= scroll.y;
            let is_out = place.x > lane.width
                || place.y > lane.height
                || place.x + place.width < 0.0
                || place.y + place.height < 0.0;
            (!is_out).then_some(place)
        };
        let seen = |part: Part| visible(self.place(part, now));
        let separators = separators.iter().copied().filter_map(|place| {
            let place = visible(place)?;
            (!moving).then(|| place.holds(div()).bg(colors.of(theme::LINE)))
        });
        let lines = lines.iter().filter_map(|line| {
            let place = seen(Part::Line(line.group))?;
            Some(
                place
                    .holds(div())
                    .rounded_full()
                    .bg(colors.of(theme::group(line.color))),
            )
        });
        let things = things.iter().filter_map(|thing| {
            let place = seen(Part::Thing(thing.key))?;
            Some(match thing.face.color {
                Some(color) => paint_chip(&thing.face, place, color, colors),
                None => paint_tab(&thing.face, place, colors),
            })
        });
        div()
            .size_full()
            .font_family(".SystemUIFont")
            .text_size(px(theme::BASE as f32))
            .child(
                lane.holds(div())
                    .overflow_hidden()
                    .children(lines)
                    .children(separators)
                    .children(things),
            )
            .child(paint_plus(plus, self.place(Part::Plus, now), colors))
    }
}

fn paint_tab(face: &Face, place: Place, colors: &Colors) -> Div {
    let is_touched = face.touch.hovered || face.touch.pressed;
    let ink = colors.of(match (face.active || is_touched, face.asleep) {
        (true, _) => theme::TEXT,
        (_, true) => theme::THIRD,
        _ => theme::SECOND,
    });
    let back = if face.active {
        Some(colors.of(theme::FRONT))
    } else if face.lifted {
        // What it goes over does not show through it.
        Some(colors.of(theme::FRAME).blend(colors.of(theme::VEIL)))
    } else {
        colors.veil(face.touch)
    };
    let end = face
        .close
        .map_or(PADDING, |(close, _)| place.width - close.x + 2.0);
    let faded = if face.asleep { ASLEEP } else { 1.0 };
    let gap = if face.pinned { 0.0 } else { ICON_GAP };
    let speaker = face.sound.drawing();
    // A pinned row at the left is a square. Keep both icons inside it.
    let tight =
        face.pinned && speaker.is_some() && place.width < PINNED_SOUND + PINNED_SOUND_GAP + ICON;
    let icon_size = if tight { TIGHT_PINNED_ICON } else { ICON };
    let icon = |name| symbol(name, icon_size, ink).mr(px(gap)).opacity(faded);
    place
        .holds(div())
        .rounded(px(RADIUS))
        .flex()
        .items_center()
        .when(face.pinned, |tab| tab.justify_center())
        .when(!face.pinned, |tab| {
            tab.pl(px(PADDING)).pr(px(end)).pb(px(TITLE_BASELINE_PAD))
        })
        .text_color(ink)
        .when(face.active, |tab| tab.font_weight(FontWeight::MEDIUM))
        .when_some(back, |tab, back| tab.bg(back))
        .when_some(speaker, |tab, name| {
            let (size, gap) = match (face.pinned, tight) {
                (_, true) => (TIGHT_PINNED_SOUND, PINNED_SOUND_GAP),
                (true, false) => (PINNED_SOUND, PINNED_SOUND_GAP),
                (false, false) => (SOUND, SOUND_GAP),
            };
            tab.child(symbol(name, size, ink).mr(px(gap)))
        })
        .when(face.private, |tab| {
            tab.child(icon(GLASSES).text_color(colors.of(theme::PRIVATE)))
        })
        .map(|tab| match &face.mark {
            _ if face.pinned && face.private => tab,
            _ if face.loading => tab.child(icon(LOADING).text_color(colors.of(theme::ACCENT))),
            Mark::Nothing if face.pinned => tab.child(icon(GLOBE)),
            Mark::Nothing => tab,
            Mark::Globe => tab.child(icon(GLOBE)),
            Mark::Inner(inner) => tab.children(drawing_of(*inner).map(icon)),
            Mark::Site(site) => tab.child(
                img(ImageSource::Render(site.picture.clone()))
                    .size(px(icon_size))
                    .mr(px(gap))
                    .flex_none()
                    .opacity(faded),
            ),
        })
        .when(!face.pinned, |tab| tab.child(title(face)))
        .when(face.asks, |tab| {
            let ink = colors.of(theme::NOTICE);
            let mark = div()
                .flex_none()
                .when(face.pinned, |mark| {
                    mark.absolute().top(px(3.0)).right(px(3.0))
                })
                .when(!face.pinned, |mark| mark.mx(px(ICON_GAP)));
            tab.child(if colors.sight.without_color {
                mark.font_weight(FontWeight::BOLD)
                    .text_color(ink)
                    .child("?")
            } else {
                mark.size(px(MARK)).rounded_full().bg(ink)
            })
        })
        .when_some(face.close, |tab, (close, touch)| {
            tab.child(
                paint_button(close, touch, SMALL_RADIUS, colors)
                    .justify_center()
                    .child(symbol(CROSS, 7.5, ink)),
            )
        })
        .when(
            face.pinned || (face.active && colors.sight.more_contrast),
            |tab| {
                let border = if colors.sight.more_contrast {
                    theme::EDGE
                } else {
                    theme::LINE
                };
                tab.child(
                    around(0.0, RADIUS)
                        .border_1()
                        .border_color(colors.of(border)),
                )
            },
        )
        .when(face.touch.focused, |tab| {
            tab.child(ring(0.0, RADIUS, colors))
        })
}

/// Over all of what has it, and `out` points more at each side.
fn around(out: f32, radius: f32) -> Div {
    div()
        .absolute()
        .top(px(-out))
        .bottom(px(-out))
        .left(px(-out))
        .right(px(-out))
        .rounded(px(radius + out))
}

/// Says where the keyboard is.
fn ring(out: f32, radius: f32, colors: &Colors) -> Div {
    around(out, radius)
        .border(px(RING))
        .border_color(colors.of(theme::ACCENT))
}

fn paint_chip(face: &Face, place: Place, color: tabs::Color, colors: &Colors) -> Div {
    let ink = colors.of(theme::ON_ACCENT);
    let veil = colors.veil(face.touch);
    place
        .holds(div())
        .rounded(px(RADIUS))
        .bg(colors.of(theme::group(color)))
        .child(
            div()
                .size_full()
                .rounded(px(RADIUS))
                .flex()
                .items_center()
                .px(px(CHIP_PADDING))
                .when_some(veil, |chip, veil| chip.bg(veil))
                .text_color(ink)
                .text_size(px(theme::NOTE as f32))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title(face)),
        )
        .when(face.asks, |chip| {
            let corner = Place {
                x: place.width - MARK,
                y: 0.0,
                width: MARK,
                height: MARK,
            };
            let mark = corner.holds(div()).rounded_full();
            chip.child(mark.bg(colors.of(theme::NOTICE)))
        })
        // Its own color can be near the accent, so the ring does not touch it.
        .when(face.touch.focused, |chip| {
            chip.child(ring(RING + 1.0, RADIUS, colors))
        })
}

fn title(face: &Face) -> Div {
    div().flex_1().min_w_0().truncate().child(face.text.clone())
}

fn paint_plus(plus: &Plus, place: Place, colors: &Colors) -> Div {
    let button = paint_button(place, plus.touch, RADIUS, colors);
    let ink = colors.of(theme::TEXT);
    let symbol = symbol(PLUS, 10.0, ink);
    match &plus.text {
        // The symbol starts where the icon of a tab does.
        Some(text) => button
            .pl(px(PADDING))
            .gap(px(ICON_GAP))
            .text_color(ink)
            .child(symbol)
            .child(text.clone()),
        None => button.justify_center().child(symbol),
    }
}

/// It only has a shape under the pointer.
fn paint_button(place: Place, touch: Touch, radius: f32, colors: &Colors) -> Div {
    let button = place.holds(div()).rounded(px(radius)).flex().items_center();
    button
        .when_some(colors.veil(touch), |button, veil| button.bg(veil))
        .when(touch.focused, |button| {
            button.child(ring(0.0, radius, colors))
        })
}

fn symbol(name: &'static str, size: f32, color: Hsla) -> Svg {
    svg()
        .path(name)
        .size(px(size))
        .flex_none()
        .text_color(color)
}

fn drawing_of(inner: Inner) -> Option<&'static str> {
    match inner {
        Inner::NewTab | Inner::Welcome => None,
        Inner::History => Some(CLOCK),
        Inner::Downloads => Some(ARROW),
        Inner::Extensions => Some(PIECE),
    }
}

/// The drawings of the buttons.
pub struct Symbols;

impl AssetSource for Symbols {
    fn load(&self, name: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let drawing: Option<&[u8]> = match name {
            CROSS => Some(
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><path d="M1 1 8 8M8 1 1 8" stroke="black" stroke-width="1.4" stroke-linecap="round"/></svg>"#,
            ),
            PLUS => Some(
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="M6 .9V11.1M.9 6H11.1" stroke="black" stroke-width="1.6" stroke-linecap="round"/></svg>"#,
            ),
            GLASSES => Some(
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 26 26"><g fill="none" stroke="black" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><circle cx="6.6" cy="16" r="4.6"/><circle cx="19.4" cy="16" r="4.6"/><path d="M11.2 15.2C12 14 14 14 14.8 15.2M2.2 14.5 4.4 6.5H6.5M23.8 14.5 21.6 6.5H19.5"/></g></svg>"#,
            ),
            GLOBE => Some(
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><g fill="none" stroke="black" stroke-width="1.1"><circle cx="8" cy="8" r="6"/><ellipse cx="8" cy="8" rx="2.7" ry="6"/><path d="M2.3 6H13.7M2.3 10H13.7"/></g></svg>"#,
            ),
            CLOCK => Some(
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><g fill="none" stroke="black" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="6"/><path d="M8 4.4V8L10.4 9.6"/></g></svg>"#,
            ),
            ARROW => Some(
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><g fill="none" stroke="black" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"><path d="M8 2.4V10M4.8 7 8 10.2 11.2 7M2.8 13.2H13.2"/></g></svg>"#,
            ),
            PIECE => Some(
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M6.1 4V3.5A1.6 1.6 0 0 1 9.3 3.5V4H12V6.7H12.5A1.6 1.6 0 0 1 12.5 9.9H12V13H3V9.9H3.4A1.6 1.6 0 0 0 3.4 6.7H3V4Z" fill="none" stroke="black" stroke-width="1.2" stroke-linejoin="round"/></svg>"#,
            ),
            LOADING => Some(
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M12.9 8A5 5 0 1 1 11.4 4.4L13 6M13 2.9V6H9.9" fill="none" stroke="black" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
            ),
            SPEAKER => Some(
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><g stroke="black" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"><path d="M1.8 5.8H4.4L7.8 2.9V13.1L4.4 10.2H1.8Z" fill="black"/><path d="M10.4 5.7Q11.9 8 10.4 10.3M12.5 3.8Q15.5 8 12.5 12.2" fill="none"/></g></svg>"#,
            ),
            SPEAKER_OFF => Some(
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><g stroke="black" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"><path d="M1.8 5.8H4.4L7.8 2.9V13.1L4.4 10.2H1.8Z" fill="black"/><path d="M10.2 5.8 14.6 10.2M14.6 5.8 10.2 10.2" fill="none"/></g></svg>"#,
            ),
            _ => None,
        };
        Ok(drawing.map(Cow::Borrowed))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(vec![
            CROSS.into(),
            PLUS.into(),
            GLASSES.into(),
            GLOBE.into(),
            CLOCK.into(),
            ARROW.into(),
            PIECE.into(),
            LOADING.into(),
            SPEAKER.into(),
            SPEAKER_OFF.into(),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32) -> Place {
        Place {
            x,
            width: 10.0,
            height: 10.0,
            ..Place::default()
        }
    }

    fn look(x: f32, is_held: bool) -> Look {
        let thing = Thing {
            key: Key::Tab(1),
            place: at(x),
            face: Face::default(),
            is_held,
        };
        Look {
            things: vec![thing],
            ..Look::default()
        }
    }

    fn motion(picture: &Picture) -> Motion {
        let own = picture
            .motions
            .iter()
            .find(|motion| motion.part == Part::Thing(Key::Tab(1)));
        *own.expect("the tab has a place")
    }

    #[test]
    fn a_new_tab_is_there_at_once_and_an_old_one_moves() {
        let mut picture = Picture::default();
        picture.show(look(0.0, false), true);
        assert!(!picture.is_moving());

        picture.show(look(100.0, false), true);
        let motion = motion(&picture);
        let since = motion.since.expect("it moves");
        assert_eq!(motion.at(since), at(0.0));
        assert_eq!(motion.at(since + MOVEMENT / 2), at(50.0));
        assert_eq!(motion.at(since + MOVEMENT * 2), at(100.0));
    }

    #[test]
    fn what_changes_its_way_starts_from_where_it_is() {
        let start = Instant::now();
        let mut motion = Motion {
            part: Part::Plus,
            from: at(0.0),
            to: at(100.0),
            since: Some(start),
        };
        motion.go(at(100.0), false, start + MOVEMENT / 2);
        assert!(
            motion.is_going(start + MOVEMENT / 2),
            "the same place does not stop it"
        );

        motion.go(at(0.0), true, start + MOVEMENT / 2);
        assert_eq!(motion.at(start + MOVEMENT / 2), at(50.0));
    }

    #[test]
    fn what_the_pointer_has_does_not_go_behind_it() {
        let mut picture = Picture::default();
        picture.show(look(0.0, false), true);
        picture.show(look(100.0, true), true);
        assert!(!picture.is_moving());
    }
}
