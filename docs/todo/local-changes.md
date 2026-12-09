# Local Changes

Change list of 2026-12-09 ([owner's list](https://claude.ai/artifact/YSV155XMQJTUr1VdT5KCdL)). Batches and effort sizes: [batches.md](batches.md). C04 → C06 → C05 → C07 share the commit area files, so they run one after another.

- [ ] **P1** C04 **Commit box with a fixed layout, as in Fork.** One grey-bordered box: single-line "Commit subject" (character counter and menu icon on its right) over a multiline "Description", split by a thin line. Click places the caret; typing never resizes anything (text scrolls inside); no blue focus border. Below: Amend on the left, Commit with a chevron on the right. A splitter between Staged and the commit area sets its height and is saved. The old "one block for everything" note is dropped.
  Check: typing 50 lines never moves the Staged list; a click mid-text puts the caret there; splitter height survives a restart; before/after screenshots.
  Effort: L · Needs: none.
- [ ] **P1** C06 **Amend as in Fork.** Ticking Amend fills subject and description from the last commit; the button reads "Amend Last Commit"; a pushed commit shows an inline warning "Amending commit that has already been pushed" left of the button (no dialog). Staged shows the whole resulting commit (last commit's files merged with newly staged ones). Unticking restores the draft and normal Staged view.
  Check: tests for prefill, pushed warning, merged Staged list and draft restore; screenshot.
  Effort: L · Needs: C04. Related: audit A09.
- [ ] **P1** C05 **Recent messages show only real commits.** Turn off the "not committed" drafts history with a hardcoded `false` constant (code stays). List only commits made in this repository by the current `user.email`. Add "Show from all repositories" in the dropdown, read from Shovel's own small log of commits made through Shovel (message, repo, date); never scan other repositories' history.
  Check: tests: typed drafts never listed; other authors' commits never listed; a commit in repo A appears in repo B only with the box ticked; no Git process runs for other repositories.
  Effort: M · Needs: C04 (menu icon). Parked follow-up: [settings.md](settings.md) C18.
- [ ] **P1** C07 **Split buttons instead of Shift-only actions.** Stage and Unstage get a chevron inside the button, behind a thin vertical divider, opening "Stage All" / "Unstage All"; Shift stays a shortcut. Commit's chevron offers "Commit and Push" (plain push; a rejected push shows the standard explanation) and "Commit and Sync" (commit, then the existing Sync).
  Check: every action reachable with the mouse alone; tests for both Commit variants, including a rejected push; screenshots.
  Effort: M · Needs: C04, C09.
