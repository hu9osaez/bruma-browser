//! Filter lists in, WebKit rule lists out.

use adblock::FilterSet;
use adblock::content_blocking::{CbRule, CbType};
use adblock::lists::ParseOptions;

/// The most rules WebKit takes in one list.
pub const MAX_RULES: usize = 50_000;

/// The JSON of each rule list. An exception only undoes rules of its own list, so every list ends with all of them.
pub fn convert(texts: Vec<String>, max_rules: usize) -> Vec<String> {
    let mut filters = FilterSet::new(true);
    for text in texts {
        filters.add_filter_list(text, ParseOptions::default());
    }
    let (mut rules, _) = filters
        .into_content_blocking()
        .expect("the set keeps the text of its filters");
    for rule in &mut rules {
        // adblock-rust takes a separator in the middle of a filter for a literal `^`.
        let url = &mut rule.trigger.url_filter;
        *url = url.replace(r"\^", "[^a-z0-9_.%-]");
    }
    let (exceptions, rules): (Vec<_>, Vec<_>) = rules
        .into_iter()
        .partition(|rule| rule.action.typ == CbType::IgnorePreviousRules);
    rules
        .chunks(max_rules - exceptions.len())
        .map(|rules| {
            let list: Vec<&CbRule> = rules.iter().chain(&exceptions).collect();
            serde_json::to_string(&list).expect("rules are plain data")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// Action and URL pattern of the rules of each list.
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
}
