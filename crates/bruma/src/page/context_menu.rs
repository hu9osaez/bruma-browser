//! The menu of a right click in a page. The process of the page writes it, always in the language of the system, because
//! sites hear that one. Its texts are the ones of WebKit, which has them in every language.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSMenu;
use objc2_foundation::*;

use bruma_core::language::Language;

/// The ones that carry something of the page or of the system inside.
const WITH_A_PLACE: [&str; 3] = ["Look Up “%@”", "Translate “%@”", "Search with %@"];

type Texts = NSDictionary<NSString, NSString>;

/// Writes the items of `menu` in the language of now, but the ones that WebKit does not know.
pub fn translate(menu: &NSMenu) {
    let to = Language::now().code();
    let system = NSLocale::preferredLanguages().firstObject();
    let system = system
        .map(|language| language.to_string())
        .unwrap_or_default();
    if system.split('-').next() == Some(to) {
        return;
    }
    let Some(webkit) = NSBundle::bundleWithIdentifier(ns_string!("com.apple.WebCore")) else {
        return;
    };
    let preferred = NSLocale::preferredLanguages();
    let own = webkit.localizations();
    let from = NSBundle::preferredLocalizationsFromArray_forPreferences(&own, Some(&preferred));
    let from = from.firstObject().map(|from| texts(&webkit, &from));
    let to = texts(&webkit, &NSString::from_str(to));
    if let Some((from, to)) = from.flatten().zip(to) {
        rename(menu, &from, &to);
    }
}

fn texts(webkit: &NSBundle, language: &NSString) -> Option<Retained<Texts>> {
    let file = webkit.URLForResource_withExtension_subdirectory_localization(
        Some(ns_string!("Localizable")),
        Some(ns_string!("strings")),
        None,
        Some(language),
    )?;
    // SAFETY: the file is of the system.
    let texts: Result<Retained<NSDictionary<NSString, AnyObject>>, _> =
        unsafe { NSDictionary::dictionaryWithContentsOfURL_error(&file) };
    let texts = texts.ok()?;
    // SAFETY: a file of this kind only has texts, by their names.
    Some(unsafe { Retained::cast_unchecked(texts) })
}

fn rename(menu: &NSMenu, from: &Texts, to: &Texts) {
    for item in menu.itemArray() {
        if let Some(title) = translated(&item.title().to_string(), from, to) {
            item.setTitle(&NSString::from_str(&title));
        }
        if let Some(inside) = item.submenu() {
            rename(&inside, from, to);
        }
    }
}

fn translated(title: &str, from: &Texts, to: &Texts) -> Option<String> {
    let of = |texts: &Texts, name: &str| {
        let text = texts.objectForKey(&NSString::from_str(name));
        text.map(|text| text.to_string())
    };
    let names = from.allKeysForObject(&NSString::from_str(title));
    let names = names.iter().map(|name| name.to_string());
    // The same word can also name a change that is undone, and that one says so after its name.
    if let Some(name) = names.min_by_key(String::len) {
        return of(to, &name);
    }
    WITH_A_PLACE.iter().find_map(|name| {
        let text = of(from, name)?;
        let (start, end) = text.split_once("%@")?;
        let inside = title.strip_prefix(start)?.strip_suffix(end)?;
        Some(of(to, name)?.replacen("%@", inside, 1))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webkit_has_the_words_of_its_menu_in_both_languages() {
        // Loads the framework that has them.
        let _ = objc2::class!(WKWebView);
        let webkit = NSBundle::bundleWithIdentifier(ns_string!("com.apple.WebCore")).unwrap();
        let [spanish, english] =
            Language::ALL.map(|one| texts(&webkit, &NSString::from_str(one.code())).unwrap());
        for (one, other) in [
            ("Copy Link", "Copiar enlace"),
            ("Paste", "Pegar"),
            ("Look Up “50% off”", "Consultar “50% off”"),
            ("Search with Google", "Buscar con Google"),
        ] {
            let to_spanish = translated(one, &english, &spanish);
            assert_eq!(to_spanish.as_deref(), Some(other));
            let to_english = translated(other, &spanish, &english);
            assert_eq!(to_english.as_deref(), Some(one));
        }
        assert_eq!(translated("Something else", &english, &spanish), None);
    }
}
