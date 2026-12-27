use std::fmt::Write;

use crate::config::rules::{Rule, When};
use crate::texts::Lang;

pub fn trial(rules: &[Rule], lang: Lang) -> (String, bool) {
    let (mut text, mut right, mut wrong, mut untested) = (String::new(), 0, 0, 0);
    for rule in rules {
        let tells = |example: &String| {
            rule.search.regex.is_match(example.as_bytes()) != (rule.when == When::Missing)
        };
        let failed = |examples: &[String], expected: bool| -> Vec<usize> {
            let examples = examples.iter().enumerate();
            examples.filter(|(_, one)| tells(one) != expected).map(|(at, _)| at + 1).collect()
        };
        let (quiet, loud) = (failed(&rule.bad, true), failed(&rule.good, false));
        let state = match (rule.good.len() + rule.bad.len(), quiet.len() + loud.len()) {
            (0, _) => {
                untested += 1;
                lang.untested().to_string()
            }
            (count, 0) => {
                right += 1;
                lang.examples_right(count)
            }
            _ => {
                wrong += 1;
                lang.examples_wrong().to_string()
            }
        };
        let _ = writeln!(text, "{}: {state}", rule.name());
        for at in quiet {
            let _ = writeln!(text, "  {}", lang.quiet_example(at, &rule.bad[at - 1]));
        }
        for at in loud {
            let _ = writeln!(text, "  {}", lang.loud_example(at, &rule.good[at - 1]));
        }
    }
    let _ = match rules.is_empty() {
        true => writeln!(text, "{}", lang.no_rules()),
        false => writeln!(text, "\n{}", lang.trial_result(right, wrong, untested)),
    };
    (text, wrong == 0)
}
