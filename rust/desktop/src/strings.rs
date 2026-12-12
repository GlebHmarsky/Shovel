//! All UI text comes from `strings.json`. Build every sentence from one template: placeholders
//! `{0}`, `{1}` (with `{0:N0}`/`{0:N1}` for regional numbers) let a translation reorder words.
//! Text that depends on a count uses `plural`, whose keys carry CLDR category suffixes.
use std::{collections::BTreeMap, sync::OnceLock};

fn lookup(key: &str) -> Option<&'static str> {
    static STRINGS: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    let strings = STRINGS.get_or_init(|| {
        serde_json::from_str(include_str!("../resources/strings.json"))
            .expect("checked embedded localization catalogue")
    });
    strings
        .get(key)
        .map(|label| label.strip_prefix('_').unwrap_or(label))
}
pub fn text(key: &str) -> String {
    lookup(key).unwrap_or(key).to_owned()
}
pub fn format(key: &str, values: &[&str]) -> String {
    format_template(&text(key), values)
}

/// The CLDR plural category of `count` in the UI language, which `strings.json` keys carry as
/// suffixes ("Key.one", "Key.other"): zero, one, two, few, many or other. English: "one" for 1,
/// else "other". A second language adds its cardinal rule here (Polish "few" for 2–4, 22–24…)
/// and only the forms its rule returns; every plural key keeps an `.other` form.
fn plural_category(count: u64) -> &'static str {
    if count == 1 { "one" } else { "other" }
}

/// The `key` form for `count` in the UI language, filled like `format`. `count` only picks
/// the form: pass it in `values` too where the text shows it ("{0} new commits").
pub fn plural(key: &str, count: u64, values: &[&str]) -> String {
    let template = lookup(&format!("{key}.{}", plural_category(count)))
        .or_else(|| lookup(&format!("{key}.other")))
        .unwrap_or(key);
    format_template(template, values)
}
fn format_template(template: &str, values: &[&str]) -> String {
    let mut result = String::new();
    let mut remaining = template;
    while let Some(start) = remaining.find(['{', '}']) {
        result.push_str(&remaining[..start]);
        remaining = &remaining[start..];
        if remaining.starts_with("{{") {
            result.push('{');
            remaining = &remaining[2..];
            continue;
        }
        if remaining.starts_with('}') {
            result.push('}');
            remaining = &remaining[if remaining.starts_with("}}") { 2 } else { 1 }..];
            continue;
        }
        let Some(end) = remaining.find('}') else {
            break;
        };
        let (field, spec) = remaining[1..end]
            .split_once(':')
            .unwrap_or((&remaining[1..end], ""));
        if let Some(value) = field
            .parse::<usize>()
            .ok()
            .and_then(|index| values.get(index))
        {
            if !spec.is_empty()
                && let Some(formatted) = crate::numbers::format(value, spec)
            {
                result.push_str(&formatted);
            } else {
                result.push_str(value);
            }
        } else {
            result.push_str(&remaining[..=end]);
        }
        remaining = &remaining[end + 1..];
    }
    result.push_str(remaining);
    result
}
#[cfg(test)]
mod tests {
    use super::*;

    /// A missing key shows its own name on screen, so every literal `text("Key")` in the
    /// desktop sources must name a catalogue entry.
    #[test]
    fn every_literal_text_key_exists_in_the_catalogue() {
        let catalogue = catalogue();
        let mut missing = Vec::new();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for entry in std::fs::read_dir(src).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "rs") || path.ends_with("strings.rs") {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            // Inline test modules may define their own `text` helper.
            let source = source.split("mod tests {").next().unwrap_or_default();
            for (at, _) in source.match_indices("text(\"") {
                // Only the catalogue function: skip `.text("…")` methods and `rich_text(`.
                let before = source[..at].chars().next_back();
                if before.is_some_and(|c| c == '.' || c == '_' || c.is_alphanumeric()) {
                    continue;
                }
                let rest = &source[at + 6..];
                let Some(end) = rest.find('"') else { continue };
                let key = &rest[..end];
                if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric()) && !catalogue.contains_key(key) {
                    missing.push(format!("{}: {key}", path.file_name().unwrap().to_string_lossy()));
                }
            }
        }
        assert!(missing.is_empty(), "keys missing from strings.json: {missing:?}");
    }
    #[test]
    fn only_catalogue_access_key_markers_are_removed_from_display_text() {
        assert_eq!(text("FileMenu"), "File");
        for original in [
            "_private_repo/FETCH_HEAD",
            "hook_failed: Review user_name",
            "_quoted_",
        ] {
            assert_eq!(text(original), original);
        }
    }

    #[test]
    fn inserted_git_text_is_never_reinterpreted_as_a_format_string() {
        assert_eq!(
            format_template("{0}: {1:N0}", &["{1:N0}", "42"]),
            "{1:N0}: 42"
        );
        assert_eq!(format_template("{0}", &["{0:N0}"]), "{0:N0}");
        assert_eq!(format_template("{{{0}}}", &["{1}}"]), "{{1}}}");
    }

    const PLURAL_CATEGORIES: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

    /// The catalogue, once each key is known to appear only once: JSON keeps the last of
    /// duplicate keys, so an earlier one would be dead text that looks live.
    fn catalogue() -> BTreeMap<String, String> {
        let source = include_str!("../resources/strings.json");
        let catalogue: BTreeMap<String, String> = serde_json::from_str(source).unwrap();
        // One entry per line, each starting with its key.
        let keys: Vec<&str> = source
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix('"')?.split_once('"').map(|(key, _)| key))
            .collect();
        let mut seen = std::collections::BTreeSet::new();
        let duplicates: Vec<&str> = keys.iter().copied().filter(|key| !seen.insert(*key)).collect();
        assert!(duplicates.is_empty(), "keys appear more than once in strings.json: {duplicates:?}");
        assert_eq!(keys.len(), catalogue.len(), "strings.json keeps one entry per line");
        catalogue
    }

    /// The placeholder indices of a template, in order, skipping `{{` and `}}`.
    fn placeholders(template: &str) -> Vec<usize> {
        let mut found = Vec::new();
        let mut rest = template;
        while let Some(start) = rest.find('{') {
            rest = &rest[start..];
            if rest.starts_with("{{") {
                rest = &rest[2..];
                continue;
            }
            let Some(end) = rest.find('}') else { break };
            let field = rest[1..end].split(':').next().unwrap_or_default();
            if let Ok(index) = field.parse() {
                found.push(index);
            }
            rest = &rest[end + 1..];
        }
        found
    }

    #[test]
    fn plural_picks_the_english_form_and_falls_back_to_other() {
        assert_eq!(plural("ActivityNewCommits", 1, &["1"]), "1 new commit");
        assert_eq!(plural("ActivityNewCommits", 0, &["0"]), "0 new commits");
        assert_eq!(plural("ActivityNewCommits", 21, &["21"]), "21 new commits");
        assert_eq!(plural("RebaseEditorResult", 1, &["1", "1"]), "1 commit becomes 1");
        assert_eq!(plural("SubmoduleMore", 1, &["1"]), "…and 1 more");
        assert_eq!(plural("NoSuchPluralKey", 2, &["2"]), "NoSuchPluralKey");
    }

    /// Plural keys are "Key.<CLDR category>" with an `.other` form, and no form needs a
    /// value the `.other` form does not take.
    #[test]
    fn plural_keys_use_cldr_categories_and_have_an_other_form() {
        let catalogue = catalogue();
        let mut problems = Vec::new();
        for (key, template) in &catalogue {
            let Some((base, category)) = key.split_once('.') else { continue };
            let Some(other) = catalogue.get(&format!("{base}.other")) else {
                problems.push(format!("{key}: no {base}.other"));
                continue;
            };
            if !PLURAL_CATEGORIES.contains(&category) {
                problems.push(format!("{key}: {category} is not a CLDR plural category"));
            }
            let allowed = placeholders(other);
            if placeholders(template).iter().any(|index| !allowed.contains(index)) {
                problems.push(format!("{key}: uses a value {base}.other does not"));
            }
        }
        assert!(problems.is_empty(), "{problems:?}");
    }

    /// A translator can reorder `{0}`..`{n}` but cannot see a gap, so templates number
    /// their values consecutively and use only the number formats `numbers` supports.
    #[test]
    fn templates_number_their_placeholders_consecutively() {
        let mut problems = Vec::new();
        for (key, template) in catalogue() {
            // A plural form may leave out a value its `.other` form shows (checked above).
            let mut indices = placeholders(&template);
            if key.contains('.') && !key.ends_with(".other") {
                continue;
            }
            indices.sort_unstable();
            indices.dedup();
            if indices.iter().enumerate().any(|(position, index)| position != *index) {
                problems.push(format!("{key}: {indices:?}"));
            }
            for spec in template.split('{').skip(1).filter_map(|field| field.split('}').next()?.split_once(':')) {
                if !["N0", "N1", "F1", "0.0"].contains(&spec.1) {
                    problems.push(format!("{key}: format {}", spec.1));
                }
            }
        }
        assert!(problems.is_empty(), "{problems:?}");
    }

    /// The top-level comma-separated items of `source`, which starts just inside a `[`,
    /// up to the matching `]`; `None` when it never closes.
    fn array_items(source: &str) -> Option<usize> {
        let (mut depth, mut items, mut pending) = (0usize, 0usize, false);
        let mut chars = source.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '"' => {
                    pending = true;
                    while let Some(c) = chars.next() {
                        match c {
                            '\\' => _ = chars.next(),
                            '"' => break,
                            _ => {}
                        }
                    }
                }
                '\'' => {
                    pending = true;
                    if chars.next() == Some('\\') {
                        chars.next();
                    }
                    if chars.peek() == Some(&'\'') {
                        chars.next();
                    }
                }
                '(' | '[' | '{' => (depth, pending) = (depth + 1, true),
                ']' if depth == 0 => return Some(items + usize::from(pending)),
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => (items, pending) = (items + 1, false),
                c if !c.is_whitespace() => pending = true,
                _ => {}
            }
        }
        None
    }

    /// Every literal `format("Key", &[…])` and `plural("Key", n, &[…])` names a template
    /// that uses exactly the values the call passes, no more and no fewer.
    #[test]
    fn format_call_sites_pass_every_value_their_template_uses() {
        let catalogue = catalogue();
        let mut problems = Vec::new();
        let mut checked = 0;
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for entry in std::fs::read_dir(src).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "rs") || path.ends_with("strings.rs") {
                continue;
            }
            let file = path.file_name().unwrap().to_string_lossy().into_owned();
            let source = std::fs::read_to_string(&path).unwrap();
            for function in ["format(", "plural("] {
                for (at, _) in source.match_indices(function) {
                    let before = source[..at].chars().next_back();
                    if before.is_some_and(|c| c == '.' || c == '_' || c.is_alphanumeric()) {
                        continue;
                    }
                    let Some(rest) = source[at + function.len()..].trim_start().strip_prefix('"') else { continue };
                    let Some(end) = rest.find('"') else { continue };
                    let key = &rest[..end];
                    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric()) {
                        continue;
                    }
                    let mut rest = rest[end + 1..].trim_start().strip_prefix(',').unwrap_or_default();
                    if function == "plural(" {
                        // Skip the count argument.
                        let Some(comma) = rest.find(',') else { continue };
                        rest = &rest[comma + 1..];
                    }
                    let Some(values) = rest.trim_start().strip_prefix("&[").and_then(array_items) else {
                        continue;
                    };
                    let templates: Vec<_> = if function == "plural(" {
                        catalogue.iter().filter(|(k, _)| k.split_once('.').is_some_and(|(b, _)| b == key)).map(|(_, t)| t).collect()
                    } else {
                        catalogue.get(key).into_iter().collect()
                    };
                    if templates.is_empty() {
                        problems.push(format!("{file}: {key} is missing from strings.json"));
                        continue;
                    }
                    checked += 1;
                    let used: Vec<_> = templates.iter().flat_map(|t| placeholders(t)).collect();
                    let highest = used.iter().max().map_or(0, |max| max + 1);
                    if highest != values {
                        problems.push(format!("{file}: {key} uses {highest} values, the call passes {values}"));
                    }
                }
            }
        }
        assert!(checked > 150, "only {checked} call sites recognized");
        assert!(problems.is_empty(), "{problems:#?}");
    }
}
