//! The page shown in place of one that did not load.

use bruma_core::language::Language;

use crate::page::certificate::ENTER;

/// `can_enter` is for a certificate that the person can let in.
pub fn html(url: &str, reason: &str, can_enter: bool) -> String {
    let url = escape(url);
    let (reason, enter) = if can_enter {
        let button = format!(
            "<button onclick=\"location = '{ENTER}:'\">{}</button>",
            t!("error.enter")
        );
        // In place of the reason of the system, which does not say when it is normal.
        let [reason, detail] = [t!("error.certificate"), t!("error.certificate_detail")];
        (format!("{reason}</p>\n<p>{detail}"), button)
    } else {
        (escape(reason), String::new())
    };
    let (language, title, again) = (
        Language::current().code(),
        t!("error.title"),
        t!("error.retry"),
    );
    format!(
        "<!DOCTYPE html>
<html lang={language}>
<meta charset=utf-8>
<title>{title}</title>
<style>
:root {{ color-scheme: light dark; font: 15px/1.5 system-ui }}
body {{ max-width: 30em; margin: 20vh auto 0; padding: 0 2em; overflow-wrap: anywhere }}
h1 {{ font-size: 1.5em; margin: 0 }}
small {{ opacity: .6 }}
button {{ font: inherit; margin-top: 1em }}
</style>
<h1>{title}</h1>
<p>{reason}</p>
<small>{url}</small><br>
<button onclick=\"location.reload()\">{again}</button> {enter}
"
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::{ENTER, html};

    #[test]
    fn nothing_from_outside_becomes_markup() {
        let page = html("http://x/?<script>&\"'", "<b>no</b>", false);
        assert!(page.contains("http://x/?&lt;script&gt;&amp;&quot;&#39;"));
        assert!(page.contains("&lt;b&gt;no&lt;/b&gt;"));
        assert!(!page.contains("<script") && !page.contains("<b>"));
    }

    #[test]
    fn only_a_certificate_has_a_way_in() {
        assert!(!html("https://x/", "no", false).contains(ENTER));
        assert!(html("https://x/", "no", true).contains(ENTER));
    }
}
