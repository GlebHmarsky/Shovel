//! Git's progress output, read one way for the header and for Activity: a progress line and
//! where it stands, the output as a terminal shows it (a carriage return rewrites its line), and
//! the object transfer a command made.

/// Activity keeps at most this much text per operation, live or finished.
pub const LIMIT: usize = 32768;

/// Where each Git progress phase sits in the whole bar, so phases that each count to 100 %
/// move one bar forward.
fn phase(title: &str) -> Option<(f32, f32)> {
    Some(match title.to_ascii_lowercase().as_str() {
        "enumerating objects" => (0., 0.05),
        "counting objects" => (0.05, 0.1),
        "compressing objects" => (0.1, 0.2),
        "receiving objects" | "unpacking objects" => (0.2, 0.85),
        "writing objects" => (0.2, 0.95),
        "resolving deltas" => (0.85, 0.95),
        "updating files" | "checking out files" => (0.95, 1.),
        "downloading lfs objects" | "uploading lfs objects" => (0., 1.),
        // Git LFS prune, after its scan.
        "deleting objects" => (0., 1.),
        _ => return None,
    })
}

/// One line of Git's progress output: the text to show and where the bar stands, when Git
/// counts that phase. Lines that are not Git's own progress (remote messages, errors) are `None`.
pub fn parse_progress(line: &str) -> Option<(String, Option<f32>)> {
    let line = line.trim();
    // Git LFS prune's scan, "8 local objects, 2 retained": a step without a known end.
    if let Some((local, retained)) = line.trim_end_matches(", done.").split_once(", ")
        && local.split_once(' ').is_some_and(|(count, rest)| {
            !count.is_empty() && count.bytes().all(|b| b.is_ascii_digit()) && rest.starts_with("local object")
        })
        && retained.ends_with(" retained")
    {
        return Some((line.to_owned(), None));
    }
    let line = line.strip_prefix("remote:").map_or(line, str::trim_start);
    let (title, rest) = line.split_once(": ")?;
    let rest = rest.trim_start();
    // Git's shapes: "45% (9/20)…", a running count "1234", or "5, done.".
    let after = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    if title.is_empty()
        || title.len() > 40
        || !title.chars().all(|c| c.is_ascii_alphabetic() || c == ' ')
        || after.len() == rest.len()
        || !(after.is_empty() || after.starts_with('%') || after.starts_with(", done"))
    {
        return None;
    }
    let percent = rest
        .split_once('%')
        .and_then(|(number, _)| number.parse::<f32>().ok())
        .filter(|percent| (0. ..=100.).contains(percent));
    let fraction = percent.zip(phase(title)).map(|(percent, (start, end))| start + (end - start) * percent / 100.);
    let shown = format!("{title}: {}", rest.split_whitespace().collect::<Vec<_>>().join(" "));
    Some((shown, fraction))
}

/// Output as a terminal shows it. Git ends each progress update with a carriage return, so the
/// next update replaces that line instead of adding one: "Writing objects: 60% (9/15)" stays a
/// single line that counts up. Feed it complete, redacted text; it keeps at most [`LIMIT`].
#[derive(Clone, Debug)]
pub struct Console {
    limit: usize,
    text: String,
    /// Where the last line starts.
    line: usize,
    /// The last line ended with a carriage return: new text replaces it.
    rewind: bool,
}

impl Default for Console {
    fn default() -> Self {
        Self { limit: LIMIT, text: String::new(), line: 0, rewind: false }
    }
}

impl Console {
    pub fn push(&mut self, text: &str) {
        for part in text.split_inclusive(['\r', '\n']) {
            // Git pads a shorter update with spaces to clear the longer one before it.
            let body = part.trim_end_matches(['\r', '\n']).trim_end();
            if !body.is_empty() {
                if self.rewind {
                    self.text.truncate(self.line);
                    self.rewind = false;
                }
                if self.text.len() + body.len() >= self.limit {
                    continue;
                }
                self.text.push_str(body);
            }
            if part.ends_with('\n') {
                self.rewind = false;
                if self.text.len() < self.limit {
                    self.text.push('\n');
                }
                self.line = self.text.len();
            } else if part.ends_with('\r') {
                self.rewind = true;
            }
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

/// `raw` with every carriage-return update folded into its final state, at its full length.
pub fn collapse(raw: &str) -> String {
    let mut console = Console { limit: usize::MAX, ..Console::default() };
    console.push(raw);
    console.text
}

/// The objects a command sent or received, from Git's last "Writing objects" (push) or
/// "Receiving objects" (fetch) line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub sent: bool,
    pub done: u64,
    pub total: u64,
    /// The rate Git showed last, as "2.3 MB/s". On the final "done" line Git reports the
    /// average over the whole transfer.
    pub rate: Option<String>,
}

pub fn transfer(output: &str) -> Option<Transfer> {
    output.rsplit(['\r', '\n']).find_map(|line| {
        let (title, rest) = line.trim().split_once(": ")?;
        let sent = match title {
            "Writing objects" => true,
            "Receiving objects" | "Unpacking objects" => false,
            _ => return None,
        };
        let (done, total) = rest.split_once('(')?.1.split_once(')')?.0.split_once('/')?;
        let rate = rest
            .split_once('|')
            .and_then(|(_, rate)| speed(rate.trim().trim_end_matches(", done.").trim()));
        Some(Transfer { sent, done: done.parse().ok()?, total: total.parse().ok()?, rate })
    })
}

/// Git's "1.20 MiB/s" or "512 bytes/s" as "1.2 MB/s" or "512 B/s".
fn speed(rate: &str) -> Option<String> {
    let (number, unit) = rate.split_once(' ')?;
    let value: f64 = number.parse().ok()?;
    let key = match unit {
        "bytes/s" => return Some(crate::strings::format("RateBytes", &[&format!("{value:.0}")])),
        "KiB/s" => "RateKilobytes",
        "MiB/s" => "RateMegabytes",
        "GiB/s" => "RateGigabytes",
        _ => return None,
    };
    Some(crate::strings::format(key, &[&format!("{value:.1}")]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carriage_returns_rewrite_their_line_and_keep_finished_lines() {
        let mut console = Console::default();
        console.push("remote: Enumerating objects: 5, done.\nCounting objects:  50% (1/2)\r");
        assert_eq!(console.text(), "remote: Enumerating objects: 5, done.\nCounting objects:  50% (1/2)");
        console.push("Counting objects: 100% (2/2)   \rCounting objects: 100% (2/2), done.\n");
        console.push("Writing objects:  40% (6/15), 1.00 MiB | 1.00 MiB/s\r");
        console.push("Writing objects: 100% (15/15), 2.50 MiB | 2.31 MiB/s, done.\r\nTotal 15\n");
        assert_eq!(
            console.text(),
            "remote: Enumerating objects: 5, done.\nCounting objects: 100% (2/2), done.\n\
             Writing objects: 100% (15/15), 2.50 MiB | 2.31 MiB/s, done.\nTotal 15\n"
        );
        let pushed = transfer(console.text()).unwrap();
        assert_eq!(pushed, Transfer { sent: true, done: 15, total: 15, rate: Some("2.3 MB/s".into()) });
        let received = transfer("Receiving objects:  45% (9/20), 1.20 MiB | 600.00 KiB/s\r").unwrap();
        assert_eq!((received.sent, received.done, received.rate.as_deref()), (false, 9, Some("600.0 KB/s")));
        assert_eq!(transfer("Writing objects: 100% (3/3), 250 bytes | 250.00 KiB/s, done.").unwrap().rate.as_deref(), Some("250.0 KB/s"));
        let mut full = Console::default();
        for _ in 0..LIMIT {
            full.push("line\n");
        }
        assert!(full.text().len() < LIMIT);
    }
}
