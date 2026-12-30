use adblock::FilterSet;
use adblock::content_blocking::{CbRule, CbType};
use adblock::lists::ParseOptions;

/// How many rules go in one list at most. WebKit takes more.
pub const MAX_RULES: usize = 50_000;

/// Raise it when the same lists give other rules, so that every Bruma converts them again.
pub const VERSION: u64 = 2;

/// The JSON of each rule list. An exception only undoes rules of its own list, so every list ends with all of them.
pub fn convert(texts: Vec<String>, max_rules: usize) -> Vec<String> {
    let mut filters = FilterSet::new(true);
    for text in texts {
        filters.add_filter_list(keep_last_separators(&text), ParseOptions::default());
    }
    let (mut rules, _) = filters
        .into_content_blocking()
        .expect("the set keeps the text of its filters");
    for rule in &mut rules {
        // adblock-rust takes a separator in the middle of a filter for a literal `^`.
        let url = &mut rule.trigger.url_filter;
        *url = url.replace(r"\^", "[^a-z0-9_.%-]");
        if is_only_a_host(url) {
            url.push_str("[/:]");
        }
    }
    let (exceptions, rules): (Vec<_>, Vec<_>) = rules
        .into_iter()
        .partition(|rule| rule.action.typ == CbType::IgnorePreviousRules);
    if max_rules <= exceptions.len() {
        return Vec::new();
    }
    rules
        .chunks(max_rules - exceptions.len())
        .map(|rules| {
            let list: Vec<&CbRule> = rules.iter().chain(&exceptions).collect();
            serde_json::to_string(&list).expect("rules are plain data")
        })
        .collect()
}

/// adblock-rust drops the separator that ends a filter, so `||google.com/log^` would also stop `google.com/logos/`.
/// It drops only one, so a second one saves it. A separator also stands for the end of the address, which WebKit's patterns cannot say in the same rule, so that goes in a filter of its own.
fn keep_last_separators(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    for line in text.lines() {
        let (pattern, options) = match line.rfind('$') {
            Some(at) => line.split_at(at),
            None => (line, ""),
        };
        let is_host = pattern
            .trim_start_matches("@@")
            .strip_prefix("||")
            .is_some_and(|rest| !rest.contains(['/', '*']));
        if pattern.ends_with('^') && !is_host && !line.starts_with('!') && !line.contains("##") {
            let address = pattern.trim_end_matches('^');
            kept.push_str(&format!("{address}^^{options}\n{address}|{options}\n"));
        } else {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    kept
}

/// Whether a pattern ends with the name of a host. An address always has a `/` or a port after it, and without them `ads.co` would also stop `ads.com`.
fn is_only_a_host(url_filter: &str) -> bool {
    url_filter
        .strip_prefix(r"^[^:]+:(//)?([^/]+\.)?")
        .is_some_and(|host| {
            !host.is_empty()
                && host
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '\\' | '.' | '-' | '_'))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn lists(filters: &str, max_rules: usize) -> Vec<Vec<(String, String)>> {
        let text = |value: &Value| value.as_str().unwrap().to_string();
        let rule = |rule: &Value| {
            (
                text(&rule["action"]["type"]),
                text(&rule["trigger"]["url-filter"]),
            )
        };
        convert(vec![filters.into()], max_rules)
            .iter()
            .map(|json| serde_json::from_str::<Vec<Value>>(json).unwrap())
            .map(|rules| rules.iter().map(rule).collect())
            .collect()
    }

    #[test]
    fn too_many_exceptions_leave_no_usable_list() {
        let lists = convert(vec!["||a.test^\n@@||a.test/1\n@@||a.test/2".into()], 2);
        assert!(lists.is_empty());
        assert!(convert(vec!["||a.test^".into()], 0).is_empty());
    }

    #[test]
    fn every_list_ends_with_all_the_exceptions() {
        // Two rules and two exceptions fit: the one for a.test, and the one adblock-rust adds for documents.
        let lists = lists("||a.test^\n@@||a.test/ok\n||b.test^\n||c.test^", 4);
        let hosts: Vec<Vec<bool>> = lists
            .iter()
            .map(|rules| {
                ["a", "b", "c"]
                    .iter()
                    .map(|host| {
                        rules[..rules.len() - 2]
                            .iter()
                            .any(|(_, url)| url.contains(&format!(r"{host}\.test")))
                    })
                    .collect()
            })
            .collect();
        assert_eq!(hosts, [[true, true, false], [false, false, true]]);
        for rules in &lists {
            let (rules, exceptions) = rules.split_at(rules.len() - 2);
            assert!(rules.iter().all(|(action, _)| action == "block"));
            assert!(
                exceptions
                    .iter()
                    .all(|(action, _)| action == "ignore-previous-rules")
            );
            assert!(exceptions[0].1.contains(r"a\.test/ok"));
        }
    }

    #[test]
    fn a_separator_in_the_middle_matches_what_ends_a_part_of_an_address() {
        assert_eq!(
            lists("/ads^banner", MAX_RULES)[0][0].1,
            "/ads[^a-z0-9_.%-]banner"
        );
    }

    #[test]
    fn a_separator_at_the_end_is_not_lost() {
        let rules = |filter| -> Vec<String> {
            lists(filter, MAX_RULES)[0]
                .iter()
                .filter(|(action, _)| action == "block")
                .map(|(_, url)| url.rsplit(")?").next().unwrap().to_string())
                .collect()
        };
        assert_eq!(rules("||ads.co^"), [r"ads\.co[/:]"]);
        assert_eq!(
            rules("||google.com/log^$domain=~accounts.google.com"),
            [r"google\.com/log[^a-z0-9_.%-]", r"google\.com/log$"]
        );
        assert_eq!(rules("/open^$image"), ["/open[^a-z0-9_.%-]", "/open$"]);
    }
}
