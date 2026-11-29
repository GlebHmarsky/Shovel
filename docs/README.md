# Documentation index

Each file covers one subject and stays short. Open only what your task needs.

| File | Read it when |
| --- | --- |
| [status.md](status.md) | You need the big picture: what is built, verified or missing |
| [product.md](product.md) | You change or explain user-visible behavior |
| [architecture.md](architecture.md) | You change code and need the crate/module map and threading rules |
| [style-guide.md](style-guide.md) | You touch windows, dialogs, controls or colors |
| [testing.md](testing.md) | Before delivering any change, and for Stable acceptance runs |
| [releases.md](releases.md) | You publish Beta or Stable, or touch signing and update feeds |
| [todo/README.md](todo/README.md) | You pick the next task; it links one file per area |
| [evidence/](evidence/) | Raw verification records (JSON). Rarely needed |
| [archive.md](archive.md) | You need old C#-era docs or the full pre-2026-11-29 history |

## Writing rules

- One subject per file, about 150 lines at most. Split a file before it grows past that.
- Write current behavior, not history. History belongs in [CHANGELOG.md](../CHANGELOG.md) and Git.
- A TODO row is one line: what, why if not obvious, and when it counts as done.
- Release evidence goes in the release notes and `evidence/`, not in these docs.
