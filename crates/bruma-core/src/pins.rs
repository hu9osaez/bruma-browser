//! Which extensions have a button of their own in the bar. The rest are in the menu with all of them.

/// The ones that have it, in the order of their buttons. Until the person chooses, all of them do.
pub fn in_bar(pinned: Option<&[String]>, installed: &[String]) -> Vec<String> {
    let pins = pinned.unwrap_or(installed).iter();
    pins.filter(|id| installed.contains(id)).cloned().collect()
}

/// What is in the bar after the person gives a button to `id`, at the end, or takes it away.
pub fn toggled(pinned: Option<&[String]>, installed: &[String], id: &str) -> Vec<String> {
    let mut pins = in_bar(pinned, installed);
    if pins.iter().any(|pin| pin == id) {
        pins.retain(|pin| pin != id);
    } else {
        pins.push(id.into());
    }
    pins
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(ids: &str) -> Vec<String> {
        ids.chars().map(String::from).collect()
    }

    #[test]
    fn nobody_loses_a_button_before_choosing() {
        assert_eq!(in_bar(None, &list("abc")), list("abc"));
        assert_eq!(toggled(None, &list("abc"), "b"), list("ac"));
    }

    #[test]
    fn the_order_is_the_one_of_the_person() {
        assert_eq!(in_bar(Some(&list("ca")), &list("abc")), list("ca"));
        assert_eq!(toggled(Some(&list("ca")), &list("abc"), "b"), list("cab"));
        assert_eq!(in_bar(Some(&[]), &list("abc")), list(""));
    }

    #[test]
    fn one_that_is_not_installed_has_none() {
        assert_eq!(in_bar(Some(&list("xa")), &list("abc")), list("a"));
    }
}
