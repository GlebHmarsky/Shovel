use std::{collections::BTreeMap, sync::OnceLock};
pub fn text(key: &str) -> String {
    static STRINGS: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    let strings = STRINGS.get_or_init(|| {
        serde_json::from_str(include_str!("../resources/strings.json"))
            .expect("checked embedded localization catalogue")
    });
    strings
        .get(key)
        .map(|label| label.strip_prefix('_').unwrap_or(label))
        .unwrap_or(key)
        .to_owned()
}
pub fn format(key: &str, values: &[&str]) -> String {
    format_template(&text(key), values)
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
        let catalogue: BTreeMap<String, String> =
            serde_json::from_str(include_str!("../resources/strings.json")).unwrap();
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
}
