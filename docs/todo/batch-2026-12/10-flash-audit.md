# Task 10: Code audit: find UI flashes and transient pop-ups (report only, no fixes)

**Priority:** Report · **Size:** L · **Depends on:** best after 5, 6, 12, 13 and 17

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** All of `rust/desktop/src` (about 44k lines without tests), read only. No code change.

- Eight passes: startup and tabs; History; Local Changes; network and history operations; sidebar and stashes; secondary windows; settings and dialogs; shared state flags.
- Run with maximum reasoning effort on a pinned commit.

## Open questions

- [ ] Run it after the fixes that rewrite the same screens (recommended), or now?
- [ ] Put the findings table in the doc (as the task says) or in docs/todo? Recommended: the doc.

## Requirements (owner, 2026-12-04)

The user sees things briefly pop up and disappear: loading text, status messages, banners, placeholders, layout jumps. They last a fraction of a second, so they can't be captured or documented by hand. Find them by reading the code.

### How to run it

- Run with the highest reasoning effort available; this is a careful logic review, not a quick scan.
- Read the code, don't look at the screen: trace every UI state change and reason about what the user would see, frame by frame.
- Do not fix anything during the audit. Output a findings list only; fixes are decided afterwards.

### What to look for

- Loading/progress text, spinners or banners that show even when the operation finishes almost instantly (no minimum delay before showing).
- Components that render an empty, placeholder or default state first and then the real data.
- Status or info messages that appear and get replaced immediately.
- Modals, panels or banners that open and close within one flow (e.g. the rebase banner from task 5).
- Layout shifts: elements that change size or position when data arrives.
- State resets during refresh or fetch that briefly clear lists, counts or selections.
- Duplicate or racing updates (two events setting the same state in quick succession).

### Output (add as a new tab or section in this doc)

A table with one row per finding: location (file and function), what the user briefly sees, when it happens, why (the code path), severity, and a suggested fix. Sort by severity.

### Acceptance criteria

- Every screen and every long operation (fetch, pull, push, sync, commit, rebase, cherry-pick, repo open, tab switch) has been traced.
- Findings table delivered; no code changed.
