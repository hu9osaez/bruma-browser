//! The page shown in place of one that did not load.

pub fn html(url: &str, reason: &str) -> String {
    let (url, reason) = (escape(url), escape(reason));
    format!(
        "<!DOCTYPE html>
<html lang=es>
<meta charset=utf-8>
<title>No se puede abrir la página</title>
<style>
:root {{ color-scheme: light dark; font: 15px/1.5 system-ui }}
body {{ max-width: 30em; margin: 20vh auto 0; padding: 0 2em; overflow-wrap: anywhere }}
h1 {{ font-size: 1.5em; margin: 0 }}
small {{ opacity: .6 }}
button {{ font: inherit; margin-top: 1em }}
</style>
<h1>No se puede abrir la página</h1>
<p>{reason}</p>
<small>{url}</small><br>
<button onclick=\"location.reload()\">Reintentar</button>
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
    use super::html;

    #[test]
    fn nothing_from_outside_becomes_markup() {
        let page = html("http://x/?<script>&\"'", "<b>no</b>");
        assert!(page.contains("http://x/?&lt;script&gt;&amp;&quot;&#39;"));
        assert!(page.contains("&lt;b&gt;no&lt;/b&gt;"));
        assert!(!page.contains("<script") && !page.contains("<b>"));
    }
}
