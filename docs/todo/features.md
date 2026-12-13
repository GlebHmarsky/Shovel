# Features: bugs and gaps

Existing features that are broken or incomplete. Optional new features are in [backlog.md](backlog.md).

## Bugs

None open.

## Gaps

- [ ] **P2** A commit that changes more than 20,000 files shows no file list at all (`diff.rs` returns `Limit` once the list reaches 20,000 entries). Show the first rows with a count of the rest.
- [ ] **P2** A branch whose upstream lies outside a narrowed fetch refspec (0.96.2): only the checked-out branch gets the by-name fallback, so the sidebar's per-branch counts stay empty for the others; a force push to some other destination outside the refspec reviews a possibly stale tracking ref (the lease still refuses safely).
- [ ] (on request) **P2** Second language, when one is wanted: a catalogue per language with English fallback chosen from the Windows UI language, its CLDR plural rule in `strings::plural_category`, digit grouping for plain `{0}` counts, longer-text checks on fixed widths, and RTL (label reordering, isolates for inserted paths and names, mirrored layout, fonts). Plural forms, regional dates and single templates are in place (0.74.0).
