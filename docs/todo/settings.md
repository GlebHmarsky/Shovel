# Settings redesign and Repository settings

Owner discussion 2026-12-10; every Settings batch ships as a **patch** version (owner). Two dialogs, and the place you open one from sets its scope; there are no scope switches inside a dialog:

- **Settings** (File → Settings…): the whole app. Nothing repository-specific.
- **Repository settings…** (right-click a repository tab, and the Repository menu): one repository. The title names it, with its tab color marker beside it.

S1 (the look, channel default) shipped in 0.92.4. Every batch: existing keys still load and save, and screenshots of every page (Light and Dark, 100% and 150%) go to the owner before shipping.

## Rules for both dialogs

- One shared settings row: label column, control, and a hover tooltip on both the label and the control. No paragraph notes on a page. Tooltips in Settings may run to 2–3 short sentences (an exception to the style guide's 10-word limit).
- Spacing: small gap between the options of one group, a clearly bigger gap between settings, more before a section heading. Use a heading only to group several settings.
- Choosing the control: a **dropdown** for a quick choice from a list that may grow (theme, file view, channel, merge tool, intervals). **Vertical radios** when the options are long, descriptive text worth reading side by side (commit layout, description marker, author pictures). **Swatches** for colors. Checkboxes for on/off.
- A dropdown in Settings is the same component the workspace uses for that choice (Local Changes file view uses the Local Changes header dropdown).
- Sliders get a track that is visible against the page in Light and Dark.
- Footer: Save, then Cancel.

## App Settings pages

General · Local Changes · History · Diff · Network · Git identity · Tools · Updates.

- **General:** Color theme (dropdown: Dark, Light). Accent color (swatches). Application scale (slider and typed value move in 1% steps; Ctrl+Plus/Minus in 10% steps; tooltip says so).
- **Local Changes:** Commit layout (radios). Files (dropdown: Plain list, Tree, Combined list). Recent messages from all repositories (checkbox). Mark drafts as "not committed" (checkbox, default off, C18).
- **History:** Labels after the commit subject (checkbox). Commit description (radios; the marker option draws History's real icon, not "↩"). Author pictures (radios: From the repository's server (GitHub, Gitea, …) / Gravatar / Initials only), with an indented "Server address (optional)" field under the first one, enabled only when it is chosen.
- **Diff:** preview stays on top. Default layout (dropdown: Unified, Side by side). Font size (slider).
- **Network:** Toolbar buttons (radios: Single Sync, Separate Pull and Push). Automatic fetch (checkbox) and Interval (dropdown: 1, 2, 5, 10, 15, 30 min, 1 h). Pull integrates by (dropdown: Merge, Rebase) and Stash local changes automatically (checkbox, on). Push tags with commits (checkbox). Always show LFS status (checkbox).
- **Git identity:** as now (global Git configuration).
- **Tools:** Open in: each app's field shows the auto-detected path in grey when empty, plus Browse…. Merge conflicts with (dropdown: "Git's setting (currently: …)", each detected tool (VS Code, Rider, Visual Studio, WinMerge, KDiff3, Beyond Compare, Meld), "Custom command…" which reveals the command field).
- **Updates:** Channel (dropdown: Shovel Beta, Shovel Stable). Check every hour (checkbox).
- A row that some repositories override shows "Changed in N repositories" on hover.

## Update channel default

A clean install (no settings file yet) starts on the channel of the package that installed it: the Stable package on Shovel Stable, the Beta package on Shovel Beta. The binaries are the same, so read it from the installed package's channel (Velopack), not the build. An existing profile never changes: on the first start of this version, a profile with no saved channel is written as Beta (what it uses today), and installing the other package later keeps the saved choice.

## Repository settings pages

Each row starts as "Same as app (current app value)", the first entry of its dropdown; on/off rows become a dropdown of Same as app / On / Off. A changed row shows an accent bar on its left and "Reset to app setting". Existing shortcuts (tab menu marker and counts, the network buttons' right-click Sync choice, Fetch/Pull/Push forms) keep working and write the same values.

- **General:** Tab color marker (swatches, None first). Show pull/push counts on the tab.
- **Network:** Toolbar buttons. Automatic fetch and interval. Pull integrates by, Stash automatically. Fetch from all remotes. Fetch tags; Push tags with commits. Always show LFS status. "Manage remotes…" opens the existing dialog (no second copy of the remotes list).
- **Sign-in:** one row per remote: host and HTTPS or SSH, and the credential helper Git uses. Read only: no "Forget saved sign-in" (owner, 2026-12-10). Nothing here shows or stores a secret.
- **Git identity:** Same as global identity, or this repository's own name and email.
- **History:** Avatar server address.
- **Tools:** Merge conflicts with.

Storage: only the identity goes into the repository's Git configuration (`git config --local`), because Git reads it when committing. Everything else stays in Shovel's settings file keyed by repository path, as the existing per-repository values do (`RepositoryNetworkButtons`, `RepositoryTabMarkers`, `RepositoryTabCounts`, `NetworkActions`). Shovel passes its pull, tag and stash choices to Git as explicit flags, so nothing else edits `.git/config`.

The Fetch/Pull/Push forms keep remembering their last choice per repository; that remembered value is the repository setting shown here, so there is one source (owner, 2026-12-10). App Settings gets the defaults it falls back to (Merge, auto-stash on, push tags off).

## Rows

- [ ] **P1** S2 **Settings pages and Tools (patch).** The eight pages above; Local Changes rows including C18; Pull/Push defaults on Network; Open in Browse and detected paths; Merge conflicts with dropdown.
  Check: tools detected in a disposable profile; old merge-tool modes map to the dropdown; screenshots.
- [ ] **P1** S3 **Repository settings (patch).** Dialog, menu entries, "Same as app" rows and Reset, Sign-in page, local identity, "Changed in N repositories" hints.
  Check: overrides and resets in disposable repositories with isolated Git configuration; existing shortcuts and the dialog stay in step.
