# Task 23: History: replace the "in sync" circle with a cloud on the branch label

**Priority:** P2 · **Size:** S · **Depends on:** 7, 9

## Plan (checked against 1595c2c, 0.80.1)

**Touches:** `history_row.rs` (`ref_labels`, `chip_width`, circle); its label tests and History screenshots; style guide.

- Combined labels already exist when the local branch's configured upstream is on the same commit. A red circle marks it; replace it with the cloud.
- A second remote keeps its own label. The graph's commit dots are not this circle and stay.
- A branch icon on diverged local labels is new.

## Open questions

- [ ] A local branch with no upstream: branch icon only (recommended)?

## Requirements (owner, 2026-12-04)

### Current behavior

When the local branch and its remote point to the same commit, the branch label shows a circle icon. It is unclear and annoying.

### Desired behavior

- In sync (master == origin/master): one combined label, the branch name with a small cloud icon next to it (the same cloud used for remotes in task 9). Meaning: this local branch is exactly what is on the server.
- Diverged: the local label shows just the branch name with the branch icon, no cloud; origin/master keeps its own remote label on its own commit.
- No circle icon anywhere.
- In-sync branches show name + cloud; diverged branches show no cloud.
- Circle icon removed from the codebase.
