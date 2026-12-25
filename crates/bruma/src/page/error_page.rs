//! The page shown in place of one that did not load.

use crate::page::certificate::ENTER;

/// `can_enter` is for a certificate that the person can let in.
pub fn html(url: &str, reason: &str, can_enter: bool) -> String {
    let url = escape(url);
    let (reason, enter) = if can_enter {
        let button =
            format!("<button onclick=\"location = '{ENTER}:'\">Entrar de todos modos</button>");
        (CERTIFICATE.to_string(), button)
    } else {
        (escape(reason), String::new())
    };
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
<button onclick=\"location.reload()\">Reintentar</button> {enter}
"
    )
}

/// In place of the reason of the system, which comes in its language and does not say when it is normal.
const CERTIFICATE: &str = "El certificado de este servidor no es de confianza.</p>
<p>Es normal en un router o en otro aparato de tu red. En cualquier otro sitio, alguien podría leer lo que escribas. Si entras, Bruma lo recuerda hasta que la cierres.";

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
