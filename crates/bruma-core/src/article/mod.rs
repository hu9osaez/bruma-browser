//! The document of the reading view: an article, and how the person likes to read.
//!
//! What a page says is hostile, and this is the only place that writes it as HTML. It arrives as a tree, only the tags
//! and attributes that are named here come out, and every text is escaped.

use std::fmt::Write;

use serde_json::Value;

use crate::theme;

const SMALLEST: u8 = 13;
const LARGEST: u8 = 33;
const STEP: u8 = 2;
const HEADING_BELOW_THE_TITLE: &str = "h2";
const WORDS_PER_MINUTE: usize = 230;
const CHARACTERS_PER_MINUTE: usize = 500;

/// How the articles look. The person chooses it once for all of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub look: Look,
    pub size_px: u8,
    pub serif: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            look: Look::System,
            size_px: 19,
            serif: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    System,
    Light,
    Sepia,
    Dark,
}

impl Look {
    pub const ALL: [Self; 4] = [Self::System, Self::Light, Self::Sepia, Self::Dark];

    pub fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Sepia => "sepia",
            Self::Dark => "dark",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|look| look.name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Look(Look),
    Serif(bool),
    Larger,
    Smaller,
    UsualSize,
}

impl Style {
    pub fn change(&mut self, change: Change) {
        match change {
            Change::Look(look) => self.look = look,
            Change::Serif(serif) => self.serif = serif,
            Change::Larger => self.size_px = (self.size_px + STEP).min(LARGEST),
            Change::Smaller => self.size_px = self.size_px.saturating_sub(STEP).max(SMALLEST),
            Change::UsualSize => self.size_px = Self::default().size_px,
        }
    }

    /// Keeps a size that comes from a file within the limits.
    pub fn sized(self, size: u64) -> Self {
        let size = size.clamp(SMALLEST.into(), LARGEST.into()) as u8;
        Self {
            size_px: size,
            ..self
        }
    }

    pub fn letter(&self) -> &'static str {
        if self.serif { "serif" } else { "sans" }
    }

    /// Changes a document that is already open. The line at the top stays there.
    pub fn script(&self) -> String {
        format!(
            "(() => {{ const root = document.documentElement, line = document.elementFromPoint(innerWidth / 2, 60), top = line?.getBoundingClientRect().top; \
             root.dataset.look = '{}'; root.dataset.letter = '{}'; root.style.fontSize = '{}px'; \
             if (scrollY > 0 && line) scrollBy(0, line.getBoundingClientRect().top - top); }})()",
            self.look.name(),
            self.letter(),
            self.size_px
        )
    }
}

pub struct Article {
    title: String,
    author: String,
    date: String,
    lang: String,
    rtl: bool,
    /// Already HTML.
    body: String,
    pub minutes: usize,
}

impl Article {
    /// From what `reader.js` answers.
    pub fn read(json: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(json).ok()?;
        let line = |key: &str| {
            let text = value[key].as_str().unwrap_or_default();
            let words: Vec<_> = text.split_whitespace().collect();
            words.join(" ").chars().take(300).collect::<String>()
        };
        let mut writer = Writer::default();
        writer.write_all(value["body"].as_array()?);
        let minutes =
            writer.words.div_ceil(WORDS_PER_MINUTE) + writer.signs / CHARACTERS_PER_MINUTE;
        (writer.words + writer.signs > 0).then(|| Self {
            title: line("title"),
            author: line("author"),
            date: line("date"),
            lang: line("lang"),
            rtl: value["rtl"].as_bool().unwrap_or_default(),
            body: writer.html,
            minutes: minutes.max(1),
        })
    }

    pub fn html(&self, style: &Style) -> String {
        let about = [&self.author, &self.date].map(|text| escaped(text));
        let mut about: Vec<_> = about.into_iter().filter(|text| !text.is_empty()).collect();
        about.push(reading_time(self.minutes));
        // Each in its own direction, for an article in Arabic with its date in Spanish.
        let about: Vec<_> = about
            .iter()
            .map(|text| format!("<bdi>{text}</bdi>"))
            .collect();
        format!(
            "<!DOCTYPE html><html lang=\"{lang}\" dir=\"{dir}\" data-look=\"{look}\" data-letter=\"{letter}\" style=\"font-size: {size}px\"><head><meta charset=\"utf-8\">\
             <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src http: https: data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\">\
             <meta name=\"viewport\" content=\"width=device-width\"><title>{title}</title><style>{css}</style></head>\
             <body><main><header><h1>{title}</h1><p>{about}</p></header>{body}</main></body></html>",
            lang = escaped(&self.lang),
            dir = if self.rtl { "rtl" } else { "ltr" },
            look = style.look.name(),
            letter = style.letter(),
            size = style.size_px,
            title = escaped(&self.title),
            css = theme::reader_css() + include_str!("reader.css"),
            about = about.join(" · "),
            body = self.body,
        )
    }
}

fn reading_time(minutes: usize) -> String {
    many!("article.minutes", minutes)
}

/// Says the time in the language of now, in an article that is already open. It is the last thing under the title.
pub fn time_script(minutes: usize) -> String {
    let text = Value::from(reading_time(minutes));
    format!("document.querySelector('header p bdi:last-child').textContent = {text}")
}

/// What a tag of the page becomes. `None` leaves only what it has inside.
fn known(tag: &str) -> Option<&str> {
    match tag {
        "h1" => Some(HEADING_BELOW_THE_TITLE),
        "h2" | "h3" | "h4" | "h5" | "h6" | "div" | "p" | "ul" | "ol" | "li" | "dl" | "dt"
        | "dd" | "blockquote" | "pre" | "figure" | "figcaption" | "table" | "caption" | "thead"
        | "tbody" | "tfoot" | "tr" | "th" | "td" | "hr" | "br" | "wbr" | "img" | "a" | "b"
        | "strong" | "i" | "em" | "u" | "s" | "del" | "ins" | "sub" | "sup" | "small" | "mark"
        | "q" | "cite" | "abbr" | "time" | "code" | "kbd" | "samp" | "var" | "bdi" | "bdo"
        | "ruby" | "rt" | "rp" | "math" | "mrow" | "mi" | "mo" | "mn" | "ms" | "mtext"
        | "mspace" | "msup" | "msub" | "msubsup" | "mfrac" | "msqrt" | "mroot" | "mover"
        | "munder" | "munderover" | "mtable" | "mtr" | "mtd" => Some(tag),
        _ => None,
    }
}

fn is_allowed(tag: &str, name: &str, value: &str) -> bool {
    let starts = |starts: &[&str]| starts.iter().any(|start| value.starts_with(start));
    let is_number = || (1..=4).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit());
    match (tag, name) {
        (_, "id") => true,
        ("a", "href") => starts(&["https://", "http://", "mailto:", "#"]),
        ("img", "src") => starts(&["https://", "http://", "data:image/"]),
        ("img", "alt") => true,
        ("img", "width" | "height") | ("ol", "start") | ("td" | "th", "colspan" | "rowspan") => {
            is_number()
        }
        _ => false,
    }
}

#[derive(Default)]
struct Writer {
    html: String,
    words: usize,
    signs: usize,
}

impl Writer {
    fn write_all(&mut self, nodes: &[Value]) {
        for node in nodes {
            self.write(node);
        }
    }

    fn write(&mut self, node: &Value) {
        if let Some(text) = node.as_str() {
            let signs = text.chars().filter(|sign| is_word(*sign)).count();
            self.signs += signs;
            let words = text
                .split_whitespace()
                .filter(|word| !word.chars().all(is_word))
                .count();
            self.words += words;
            return self.html.push_str(&escaped(text));
        }
        let Some([tag, attributes, children @ ..]) = node.as_array().map(Vec::as_slice) else {
            return;
        };
        let Some(tag) = tag.as_str().and_then(known) else {
            return self.write_all(children);
        };
        // A wide table moves on its own, and not the whole article.
        if tag == "table" {
            self.html.push_str("<div class=\"wide\">");
        }
        self.html.push('<');
        self.html.push_str(tag);
        for (name, value) in attributes.as_object().into_iter().flatten() {
            if let Some(value) = value.as_str().filter(|value| is_allowed(tag, name, value)) {
                // Writing in a string does not fail.
                let _ = write!(self.html, " {name}=\"{}\"", escaped(value));
            }
        }
        self.html.push('>');
        if !matches!(tag, "img" | "br" | "wbr" | "hr") {
            self.write_all(children);
            let _ = write!(self.html, "</{tag}>");
        }
        if tag == "table" {
            self.html.push_str("</div>");
        }
    }
}

/// Whether `sign` is a word on its own, or most of one.
fn is_word(sign: char) -> bool {
    matches!(sign, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}')
}

pub(crate) fn escaped(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for sign in text.chars() {
        match sign {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            '\'' => safe.push_str("&#39;"),
            _ => safe.push(sign),
        }
    }
    safe
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn body(nodes: Value) -> String {
        let article = Article::read(&json!({ "title": "t", "body": nodes }).to_string());
        article.expect("an article").body
    }

    #[test]
    fn writes_what_an_article_has() {
        let nodes = json!([
            ["h1", {}, "Uno & dos"],
            ["p", {}, "Un ", ["a", { "href": "https://a.test/?a=1&b=2" }, "enlace"], ["br", {}]],
            ["ol", { "start": "3" }, ["li", { "id": "nota" }, "tres"]],
            ["img", { "alt": "\"yo\"", "src": "https://a.test/a.png", "width": "20" }],
        ]);
        assert_eq!(
            body(nodes),
            "<h2>Uno &amp; dos</h2><p>Un <a href=\"https://a.test/?a=1&amp;b=2\">enlace</a><br></p>\
             <ol start=\"3\"><li id=\"nota\">tres</li></ol>\
             <img alt=\"&quot;yo&quot;\" src=\"https://a.test/a.png\" width=\"20\">"
        );
    }

    #[test]
    fn nothing_that_runs_or_covers_the_window_gets_through() {
        for (node, safe) in [
            (json!(["script", {}, "x()"]), "x()"),
            (json!(["style", {}, "a"]), "a"),
            (json!(["iframe", { "src": "https://a.test" }, "a"]), "a"),
            (json!(["form", { "action": "/" }, ["input", {}], "a"]), "a"),
            (json!(["base", { "href": "https://a.test" }, "a"]), "a"),
            (json!(["p onclick=x()", {}, "a"]), "a"),
            (json!(["P", {}, "a"]), "a"),
            (
                json!(["p", { "onclick": "x()", "style": "position:fixed", "class": "wide" }, "a"]),
                "<p>a</p>",
            ),
            (json!(["a", { "href": "javascript:x()" }, "a"]), "<a>a</a>"),
            (json!(["a", { "href": " javascript:x()" }, "a"]), "<a>a</a>"),
            (
                json!(["a", { "href": "data:text/html,a", "target": "_blank" }, "a"]),
                "<a>a</a>",
            ),
            (json!(["a", { "href": "file:///etc" }, "a"]), "<a>a</a>"),
            (
                json!(["p", {}, "a", ["img", { "src": "javascript:x()", "onerror": "x()", "width": "9%" }]]),
                "<p>a<img></p>",
            ),
            (
                json!(["a", { "href": "https://a.test/\"onclick=\"x()" }, "a"]),
                "<a href=\"https://a.test/&quot;onclick=&quot;x()\">a</a>",
            ),
            (
                json!("</main><script>x()</script>"),
                "&lt;/main&gt;&lt;script&gt;x()&lt;/script&gt;",
            ),
            (
                json!(["p", { "a><script>": "b" }, "a", 1, null, {}]),
                "<p>a</p>",
            ),
        ] {
            assert_eq!(body(json!([node])), safe, "{node}");
        }
    }

    #[test]
    fn what_goes_around_the_text_is_escaped_too() {
        let bad = "\"><script>x()</script>";
        let json = json!({ "title": bad, "author": bad, "date": bad, "lang": bad, "body": ["a"] });
        let html = Article::read(&json.to_string())
            .unwrap()
            .html(&Style::default());
        assert!(!html.contains("<script"));
        assert_eq!(html.matches("&lt;script&gt;").count(), 5);
    }

    #[test]
    fn says_how_long_it_takes() {
        let minutes = |text: String| {
            let article = Article::read(&json!({ "body": [text] }).to_string());
            article.map(|article| article.minutes)
        };
        assert_eq!(minutes("palabra ".repeat(3)), Some(1));
        assert_eq!(minutes("palabra ".repeat(2300)), Some(10));
        assert_eq!(minutes("月".repeat(5000)), Some(10));
        assert_eq!(minutes(" ".into()), None);
        assert!(Article::read("null").is_none() && Article::read("").is_none());
    }

    #[test]
    fn the_size_has_two_ends() {
        let mut style = Style::default();
        (0..50).for_each(|_| style.change(Change::Larger));
        assert_eq!(style.size_px, LARGEST);
        (0..50).for_each(|_| style.change(Change::Smaller));
        assert_eq!(style.size_px, SMALLEST);
        assert_eq!(style.sized(9000).size_px, LARGEST);
    }
    #[test]
    fn a_few_signs_do_not_hide_the_words_around_them() {
        let words = "word ".repeat(2300);
        let json = format!(r#"{{"body":["{} 中"],"title":"t"}}"#, words.trim());
        let article = Article::read(&json).unwrap();
        assert!(article.minutes >= 10, "{}", article.minutes);
    }
}
