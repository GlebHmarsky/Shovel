//! Partial patches for selected changed lines of one file's native unified diff.
//! The UI supplies only line indices into a patch Git produced; the text comes from
//! that verified patch. Forward application (stage) keeps selected `+`/`-` lines,
//! drops unselected `+` lines and keeps unselected `-` lines as context. Reverse
//! application (unstage, discard) keeps the patch's new side intact instead: it
//! drops unselected `-` lines and keeps unselected `+` lines as context.
use crate::working::Error;
use std::collections::BTreeSet;

struct Hunk {
    /// Index of the `@@` line; the body follows up to `end`.
    start: usize,
    end: usize,
    old: (u32, u32),
    new: (u32, u32),
    /// Text after the closing `@@`, such as a function name.
    section: String,
}

const MODES: [&str; 2] = ["100644", "100755"];
const NO_NEWLINE: &str = "\\ No newline at end of file";

fn range(value: &str, prefix: char) -> Option<(u32, u32)> {
    let value = value.strip_prefix(prefix)?;
    let (start, count) = value.split_once(',').unwrap_or((value, "1"));
    Some((start.parse().ok()?, count.parse().ok()?))
}

/// Validates the file header and hunks of a one-file patch.
fn parse(lines: &[&str]) -> Result<(usize, Vec<Hunk>), Error> {
    let first = lines.iter().position(|line| line.starts_with("@@")).ok_or(Error::LineUnsupported)?;
    if lines.last() != Some(&"") || !lines[0].starts_with("diff --git ") {
        return Err(Error::LineUnsupported);
    }
    for line in &lines[1..first] {
        let mode = if let Some(mode) = line.strip_prefix("new file mode ").or_else(|| line.strip_prefix("deleted file mode ")) {
            Some(mode)
        } else if let Some(index) = line.strip_prefix("index ") {
            index.split_once(' ').map(|(_, mode)| mode)
        } else if line.starts_with("--- ") || line.starts_with("+++ ") {
            None
        } else {
            // Mode changes, renames, copies and binary markers.
            return Err(Error::LineUnsupported);
        };
        if mode.is_some_and(|mode| !MODES.contains(&mode)) {
            return Err(Error::LineUnsupported);
        }
    }
    if !lines[..first].iter().any(|line| line.starts_with("--- ")) || !lines[..first].iter().any(|line| line.starts_with("+++ ")) {
        return Err(Error::LineUnsupported);
    }
    let mut hunks = vec![];
    let mut i = first;
    let last = lines.len() - 1;
    while i < last {
        let tail = lines[i].strip_prefix("@@ ").ok_or(Error::Invalid)?;
        let (numbers, section) = tail.split_once(" @@").ok_or(Error::Invalid)?;
        let (old, new) = numbers.split_once(' ').ok_or(Error::Invalid)?;
        let (old, new) = (range(old, '-').ok_or(Error::Invalid)?, range(new, '+').ok_or(Error::Invalid)?);
        let start = i;
        i += 1;
        let (mut old_count, mut new_count) = (0, 0);
        while i < last && !lines[i].starts_with("@@") {
            match lines[i].as_bytes().first() {
                Some(b' ') => (old_count, new_count) = (old_count + 1, new_count + 1),
                Some(b'-') => old_count += 1,
                Some(b'+') => new_count += 1,
                _ if lines[i] == NO_NEWLINE => {}
                _ => return Err(Error::Invalid),
            }
            i += 1;
        }
        if (old_count, new_count) != (old.1, new.1) {
            return Err(Error::Invalid);
        }
        hunks.push(Hunk { start, end: i, old, new, section: section.to_owned() });
    }
    Ok((first, hunks))
}

/// 0-based position of a range: an empty range sits after line `start`.
fn position((start, count): (u32, u32)) -> i64 {
    if count == 0 { start as i64 } else { start as i64 - 1 }
}
fn start(position: i64, count: u32) -> i64 {
    if count == 0 { position } else { position + 1 }
}

/// A patch that applies only `selected` (indices into `patch.split('\n')`), forward
/// for staging or with `--reverse` for unstaging and discarding.
pub(crate) fn select(patch: &str, selected: &[usize], reverse: bool) -> Result<Vec<u8>, Error> {
    let lines = patch.split('\n').collect::<Vec<_>>();
    let (first, hunks) = parse(&lines)?;
    let changed = |index: usize| {
        hunks.iter().any(|hunk| hunk.start < index && index < hunk.end)
            && matches!(lines[index].as_bytes().first(), Some(b'+' | b'-'))
    };
    let mut chosen = selected.iter().copied().collect::<BTreeSet<_>>();
    if chosen.is_empty() || chosen.iter().any(|index| !changed(*index)) {
        return Err(Error::LineSelection);
    }
    if (0..lines.len()).filter(|index| changed(*index)).all(|index| chosen.contains(&index)) {
        // Every change: Git's own patch, including file creation or deletion.
        return Ok(patch.as_bytes().to_vec());
    }
    if !reverse {
        // Appending after a last line without a newline also changes that line's
        // ending; Git shows it as the line removed and added again. Include that
        // pair, or refuse when the replacement differs.
        for hunk in &hunks {
            for index in hunk.start + 1..hunk.end {
                let ends_old = lines[index].starts_with('-') && lines.get(index + 1) == Some(&NO_NEWLINE);
                if !ends_old || chosen.contains(&index) || !(index..hunk.end).any(|later| chosen.contains(&later) && lines[later].starts_with('+')) {
                    continue;
                }
                let twin = (index + 1..hunk.end)
                    .find(|later| !chosen.contains(later) && lines[*later].starts_with('+') && lines[*later][1..] == lines[index][1..])
                    .ok_or(Error::LineEndOfFile)?;
                chosen.extend([index, twin]);
            }
        }
    }
    let mut output = String::with_capacity(patch.len());
    let mut body = String::new();
    let mut delta = 0i64;
    let (mut total_old, mut total_new) = (0u32, 0u32);
    for hunk in &hunks {
        if !(hunk.start + 1..hunk.end).any(|index| chosen.contains(&index)) {
            continue;
        }
        body.clear();
        let (mut old, mut new) = (0u32, 0u32);
        // Whether the previous patch line was kept, and the sides a "No newline" marker ended.
        let mut kept = false;
        let (mut old_ended, mut new_ended) = (false, false);
        let mut last = ' ';
        for (index, line) in lines.iter().enumerate().take(hunk.end).skip(hunk.start + 1) {
            let kind = if *line == NO_NEWLINE {
                if kept {
                    body.push_str(line);
                    body.push('\n');
                    old_ended |= last != '+';
                    new_ended |= last != '-';
                }
                continue;
            } else {
                match (line.as_bytes()[0], chosen.contains(&index), reverse) {
                    (b' ', ..) | (b'-', false, false) | (b'+', false, true) => ' ',
                    (b'-', true, _) => '-',
                    (b'+', true, _) => '+',
                    _ => {
                        kept = false;
                        continue;
                    }
                }
            };
            if (kind != '+' && old_ended) || (kind != '-' && new_ended) {
                return Err(Error::LineEndOfFile);
            }
            old += u32::from(kind != '+');
            new += u32::from(kind != '-');
            body.push(kind);
            body.push_str(&line[1..]);
            body.push('\n');
            kept = true;
            last = kind;
        }
        // The side the patch is applied to keeps its original position.
        let (old_start, new_start) = if reverse {
            let at = position(hunk.new) - delta;
            (start(at, old), hunk.new.0 as i64)
        } else {
            let at = position(hunk.old) + delta;
            (hunk.old.0 as i64, start(at, new))
        };
        if old_start < 0 || new_start < 0 {
            return Err(Error::Invalid);
        }
        output.push_str(&format!("@@ -{old_start},{old} +{new_start},{new} @@{}\n", hunk.section));
        output.push_str(&body);
        delta += new as i64 - old as i64;
        total_old += old;
        total_new += new;
    }
    // A partial creation keeps old lines as context, and a partial deletion keeps
    // new lines: both become modifications of the existing index or worktree file.
    let header = &lines[..first];
    let created = header.contains(&"--- /dev/null") && total_old > 0;
    let deleted = header.contains(&"+++ /dev/null") && total_new > 0;
    let named = |prefix: &str, side: char| {
        header.iter().find_map(|line| line.strip_prefix(prefix)).map(|path| match path.strip_prefix('"') {
            Some(quoted) => format!("\"{side}{}", &quoted[1..]),
            None => format!("{side}{}", &path[1..]),
        })
    };
    let mut head = String::new();
    for line in header {
        let line = if created && *line == "--- /dev/null" {
            format!("--- {}", named("+++ ", 'a').ok_or(Error::Invalid)?)
        } else if deleted && *line == "+++ /dev/null" {
            format!("+++ {}", named("--- ", 'b').ok_or(Error::Invalid)?)
        } else if (created || deleted)
            && (line.starts_with("new file mode ") || line.starts_with("deleted file mode ") || line.starts_with("index "))
        {
            continue;
        } else {
            (*line).to_owned()
        };
        head.push_str(&line);
        head.push('\n');
    }
    head.push_str(&output);
    Ok(head.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    const MODIFIED: &str = "diff --git a/f.txt b/f.txt\nindex 1111111..2222222 100644\n--- a/f.txt\n+++ b/f.txt\n@@ -1,4 +1,5 @@ fn top\n one\n-two\n+TWO\n+extra\n three\n four\n@@ -10,2 +11,2 @@\n ten\n-eleven\n+ELEVEN\n";
    fn build(patch: &str, selected: &[usize], reverse: bool) -> String {
        String::from_utf8(select(patch, selected, reverse).unwrap()).unwrap()
    }
    fn index(patch: &str, text: &str) -> usize {
        patch.split('\n').position(|line| line == text).unwrap()
    }

    #[test]
    fn forward_and_reverse_selections_rewrite_only_their_hunks() {
        let header = "diff --git a/f.txt b/f.txt\nindex 1111111..2222222 100644\n--- a/f.txt\n+++ b/f.txt\n";
        // Staging one added line drops the other and keeps the removal as context.
        assert_eq!(
            build(MODIFIED, &[index(MODIFIED, "+extra")], false),
            format!("{header}@@ -1,4 +1,5 @@ fn top\n one\n two\n+extra\n three\n four\n")
        );
        // A removed line alone; the later hunk is not part of the patch.
        assert_eq!(
            build(MODIFIED, &[index(MODIFIED, "-two")], false),
            format!("{header}@@ -1,4 +1,3 @@ fn top\n one\n-two\n three\n four\n")
        );
        // A later hunk shifts by the earlier selected hunk's change in length.
        assert_eq!(
            build(MODIFIED, &[index(MODIFIED, "+extra"), index(MODIFIED, "-eleven")], false),
            format!("{header}@@ -1,4 +1,5 @@ fn top\n one\n two\n+extra\n three\n four\n@@ -10,2 +11,1 @@\n ten\n-eleven\n")
        );
        // Reverse keeps the new side: unselected additions become context.
        assert_eq!(
            build(MODIFIED, &[index(MODIFIED, "+TWO"), index(MODIFIED, "+ELEVEN")], true),
            format!("{header}@@ -1,4 +1,5 @@ fn top\n one\n+TWO\n extra\n three\n four\n@@ -10,1 +11,2 @@\n ten\n+ELEVEN\n")
        );
        let all = MODIFIED.split('\n').enumerate().filter(|(_, l)| l.starts_with(['+', '-']) && !l.starts_with("+++") && !l.starts_with("---")).map(|(i, _)| i).collect::<Vec<_>>();
        assert_eq!(build(MODIFIED, &all, false), MODIFIED, "every change is Git's own patch");
        for wrong in [vec![], vec![0], vec![index(MODIFIED, " one")]] {
            assert!(matches!(select(MODIFIED, &wrong, false), Err(Error::LineSelection)));
        }
    }

    #[test]
    fn creation_deletion_end_of_file_and_unsupported_headers() {
        let created = "diff --git a/n.txt b/n.txt\nnew file mode 100644\nindex 0000000..3333333\n--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1,3 @@\n+a\r\n+b\r\n+c\n\\ No newline at end of file\n";
        assert_eq!(
            build(created, &[index(created, "+b\r")], false),
            "diff --git a/n.txt b/n.txt\nnew file mode 100644\nindex 0000000..3333333\n--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1,1 @@\n+b\r\n",
            "a partial new file is still created, with CRLF kept"
        );
        assert_eq!(
            build(created, &[index(created, "+c")], true),
            "diff --git a/n.txt b/n.txt\n--- a/n.txt\n+++ b/n.txt\n@@ -1,2 +1,3 @@\n a\r\n b\r\n+c\n\\ No newline at end of file\n",
            "unstaging part of a new file modifies it"
        );
        let deleted = "diff --git a/d.txt b/d.txt\ndeleted file mode 100644\nindex 3333333..0000000\n--- a/d.txt\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-a\n-b\n";
        assert_eq!(
            build(deleted, &[index(deleted, "-a")], false),
            "diff --git a/d.txt b/d.txt\n--- a/d.txt\n+++ b/d.txt\n@@ -1,2 +1,1 @@\n-a\n b\n"
        );
        assert_eq!(
            build(deleted, &[index(deleted, "-b")], true),
            "diff --git a/d.txt b/d.txt\ndeleted file mode 100644\nindex 3333333..0000000\n--- a/d.txt\n+++ /dev/null\n@@ -1,1 +0,0 @@\n-b\n"
        );
        // Appending after a last line without a newline takes its ending change along.
        let ending = "diff --git a/e.txt b/e.txt\nindex 1111111..2222222 100644\n--- a/e.txt\n+++ b/e.txt\n@@ -1,2 +1,4 @@\n a\n-b\n\\ No newline at end of file\n+b\n+c\n+d\n\\ No newline at end of file\n";
        assert_eq!(
            build(ending, &[index(ending, "+c")], false),
            "diff --git a/e.txt b/e.txt\nindex 1111111..2222222 100644\n--- a/e.txt\n+++ b/e.txt\n@@ -1,2 +1,3 @@\n a\n-b\n\\ No newline at end of file\n+b\n+c\n"
        );
        let changed = ending.replace("+b\n+c", "+B\n+c");
        assert!(matches!(select(&changed, &[index(&changed, "+c")], false), Err(Error::LineEndOfFile)));
        for header in ["old mode 100644\nnew mode 100755\n", "similarity index 90%\nrename from a\nrename to b\n"] {
            let patch = MODIFIED.replacen("index ", &format!("{header}index "), 1);
            assert!(matches!(select(&patch, &[index(&patch, "-two")], false), Err(Error::LineUnsupported)));
        }
        let link = created.replace("100644", "120000");
        assert!(matches!(select(&link, &[index(&link, "+a\r")], false), Err(Error::LineUnsupported)));
    }
}
