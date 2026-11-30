# Status — Shovel 0.55.0 (2026-11-29)

🟢 done · 🟠 partly done · 🔴 not started

**Built** means the feature works in code and automated tests. **Checked live** means it was exercised in the installed app with real keyboard and mouse. Live checks happen during Stable acceptance runs ([testing.md](testing.md)), so most rows are 🟠 there until the next run.

## Everyday Git

| Area | Built | Checked live | What is left |
| --- | --- | --- | --- |
| Open, init, clone repositories | 🟢 | 🟠 | Unusual states (bare, shallow, sparse); hosted sign-in during clone |
| History graph, streaming, refresh | 🟢 | 🟠 | Opening speed: 0.8–1.4 s for first rows against a 0.4 s target |
| Commit details and changed files | 🟢 | 🟠 | — |
| Local Changes: stage, unstage, commit, amend | 🟢 | 🟠 | — |
| Hunk staging | 🟢 | 🟠 | Single-line staging (backlog) |
| Diff viewer | 🟠 | 🟠 | **Previous/Next Change is broken** and was hidden; image previews (backlog) |
| Fetch, Pull, Push, automatic fetch | 🟢 | 🟠 | Force-with-lease push (backlog) |
| Sign-in (askpass, credential manager, SSH) | 🟢 | 🟠 | Browser sign-in and interactive signing prompts need live checks |
| Branches: create, checkout, delete, upstream | 🟢 | 🟠 | — |
| Remotes: add, edit, remove | 🟢 | 🟠 | — |
| Reset, revert, cherry-pick, undo last commit | 🟢 | 🟠 | — |
| Merge/rebase recovery (Continue, Abort) | 🟢 | 🟠 | Interactive rebase editor (backlog) |
| Stashes | 🟢 | 🟠 | — |
| Conflict resolution and external merge tool | 🟢 | 🟠 | Legacy/BOM-less encodings |
| File History, Blame, historical file actions | 🟢 | 🔴 | Shipped in 0.55.0; not yet checked live |
| Submodules (open, update, sync) | 🟢 | 🟠 | Add, remove, deinit, recursive (backlog) |
| Worktrees, tags, bisect, Git Flow, LFS setup | 🟢 | 🟠 | Broader management; LFS locks and migration (backlog) |
| Reflog browser | 🔴 | — | Backlog |

## Application

| Area | Built | Checked live | What is left |
| --- | --- | --- | --- |
| Native Windows app and askpass helper | 🟢 | 🟢 | — |
| Tabs, restored workspace, history cache | 🟢 | 🟠 | — |
| Commands survive closing their tab | 🟢 | 🟠 | — |
| Commit drafts survive restarts and failures | 🟢 | 🟠 | — |
| Settings, themes, accent colors, scale | 🟢 | 🟠 | High contrast, mixed-DPI monitors, screen readers |
| Dialogs (centered, modal, keyboard) | 🟢 | 🟠 | Checks from the 0.54.0 dialog audit |
| Activity window and error output | 🟢 | 🟠 | — |
| Graphics fallback for old GPUs, VMs and Remote Desktop | 🔴 | — | Planned; see [todo/platform.md](todo/platform.md) |

## Delivery and upkeep

| Area | Built | Checked live | What is left |
| --- | --- | --- | --- |
| CI build and automatic Beta publishing | 🟢 | 🟢 | — |
| In-app updates (signed feed) | 🟢 | 🟠 | Final checks for failed or interrupted updates, repair and uninstall |
| Stable promotion | 🟢 | 🟢 | Repeatable acceptance run before each Stable |
| Windows publisher signing (SmartScreen) | 🔴 | — | Decision pending; see [releases.md](releases.md#code-signing) |
| Update key backup | 🔴 | — | Owner action; see [releases.md](releases.md#update-signing-key) |
| Remove C# leftovers and "Rust" naming | 🟠 | — | [todo/cleanup.md](todo/cleanup.md) |
| Split oversized source files | 🔴 | — | [todo/code-structure.md](todo/code-structure.md) |
