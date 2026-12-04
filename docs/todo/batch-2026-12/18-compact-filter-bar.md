# Task 18: Local Changes: compact top bar with collapsible search

**Priority:** P2 · **Size:** M · **Depends on:** 13

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `commit_file_filter.rs`, `commit_file_list.rs`, `commit_window.rs`, `commit_message.rs` (`FILE_LISTS_MINIMUM`); `commit_file_view_tests`; style guide.

- The view-mode dropdown exists and persists; it needs icons next to its labels. Magnifier, collapse and Ctrl+F are missing.
- **Contradiction:** the style guide allows only two animations and no layout jumps. Needs your exception; "reduce animations" stays honored.
- The bar is 28 px; 1.5 to 2 times shorter is 14 to 19 px. 18 px fits the target and still leaves a usable click area.
- There are no filter options today besides the text.

## Open questions

- [ ] Expanding: grow to 28 px (a small list shift, recommended because you asked for a smooth expansion) or stay one height?
- [ ] What are the "filter options"? Recommended: the text field only.

## Requirements (owner, 2026-12-04)

### Current behavior

The top bar of Local Changes always shows the full search/filter field and is visually loud.

### Desired behavior

- By default the bar is compact: about 1.5–2× shorter than now, with no search field shown.
- A small magnifier icon sits in the corner of the bar.
- Clicking the magnifier expands the bar with a smooth animation: the icon slides into the bar and becomes the leading icon of the search field, the text field appears and gets focus, and the filter options show.
- The bar collapses back to compact on Esc, or when the field loses focus while empty. While a filter is active, the bar stays expanded so it is clear the list is filtered.
- The view mode control (plain list, tree, combined) becomes a smaller icon. Clicking it opens a small dropdown listing each mode with its icon and a text label, the current one marked.

### Acceptance criteria

- Compact bar by default, noticeably shorter, no visible search field.
- Magnifier click animates the expansion and focuses the field; Esc or blur on empty collapses it.
- Active filter keeps the bar expanded.
- View mode is a small icon with a labelled dropdown; the choice persists.
- Ctrl+F in Local Changes also expands the search.
