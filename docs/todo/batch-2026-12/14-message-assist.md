# Task 14: Commit message: autocomplete and spell check (as in Git Extensions)

**Priority:** P2 · **Size:** L · **Depends on:** 13, 15, 16

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `commit_message.rs`, new modules for suggestions and spelling; `Cargo.toml` (a `windows` feature).

- Nothing exists. File-name autocomplete is the cheap part; reading all diffs for identifiers adds Git work on every refresh, so start with the open diff only.
- Spelling can use Windows' own checker on a worker thread (no bundled dictionary). Adding a word writes the Windows user dictionary.
- Keys clash with Enter (to description), Esc (closes the Commit window) and Ctrl+Enter; the popup must take them first.

## Open questions

- [ ] Use the Windows spell checker with the user's installed languages (recommended)?
- [ ] Ship autocomplete first and spelling as a second step (recommended)?

## Requirements (owner, 2026-12-04)

### Autocomplete

- While typing in the subject or description, suggest names from the current changes: file names and paths from Staged and Unstaged, and, where cheap to get, identifiers from the changed lines (function, class, variable names).
- Show a small popup under the caret after 2–3 typed characters that match (prefix first, then contains / fuzzy).
- Keys: Up/Down move through suggestions, Tab or Enter accepts, Esc closes. When the popup is closed, Tab and Enter behave normally.
- Tab is the most common accept key in editors (VS Code, JetBrains IDEs accept with both Tab and Enter), so both are supported.

### Spell check

- Underline misspelled words in the subject and description; right-click shows suggestions and "Add to dictionary".
- File names and code identifiers from the current changes are never flagged.

### Acceptance criteria

- Typing part of a changed file's name shows it in the popup; Tab or Enter inserts it.
- Up/Down navigation and Esc work; normal Tab/Enter unaffected when the popup is closed.
- Suggestions update when files are staged, unstaged or discarded.
- Misspellings are underlined with suggestions; changed-file names and identifiers are not flagged.
