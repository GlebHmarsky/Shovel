# UI

Owner-reported UI work from the 2026-11-29 inbox. Rules that apply everywhere (status badges, no layout jumps, modals) are in [../style-guide.md](../style-guide.md). Owner decisions are dated in the rows.

## History rows and ref labels

- [ ] **P1** Owner review: the first tag color (muted blue-violet) is in; adjust it if it reads wrong.

## Header

- [ ] **P2** Name the target in the busy header ("Pulling origin/master…", today "Pulling…"). Activity runs do not keep the network target; `operations.rs` needs to store it for `header_status.rs`.

Owner decision 2026-11-29: staging, unstaging, history loading, locating a commit and "Reading changes" never roll the header.

## Settings

- [ ] **P1** Owner review: the restored muted Orange is the old History lane orange (#DBA24A dark, #855812 light). Confirm it is the one remembered.
