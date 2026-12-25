//! Prints what Emblem's reading mode takes out of a saved page, and how long that took.

use std::time::{Duration, Instant};

use emblem_domain::reader::{Block, Budget, extract};
use emblem_primitives::SiteUrl;

/// What its engine gives it.
struct Clock(Instant);

impl Budget for Clock {
    fn spent(&self) -> bool {
        self.0.elapsed() > Duration::from_millis(250)
    }
}

fn main() {
    let file = std::env::args().nth(1).expect("a saved page");
    let html = std::fs::read_to_string(file).expect("a page to read");
    let base = SiteUrl::parse("https://example.com/").expect("an address");
    let start = Instant::now();
    let article = extract(&html, &base, &Clock(start));
    let ms = start.elapsed().as_millis();
    let blocks = article.into_iter().flat_map(|article| article.blocks);
    let texts = blocks.filter_map(|block| match block {
        Block::Heading { text, .. }
        | Block::Paragraph(text)
        | Block::Quote(text)
        | Block::ListItem { text, .. }
        | Block::Preformatted(text) => Some(text),
        Block::Image { .. } => None,
    });
    let text = texts.collect::<Vec<_>>().join("\n");
    println!("{}", serde_json::json!({ "text": text, "ms": ms }));
}
