# Testing: speed and size

Goal: level 1 under 2 minutes after the build, the full desktop suite under 10 minutes. See [../testing.md](../testing.md#time-budget).

- [ ] **P1** Time every desktop test with a small wrapper script (libtest's `--report-time` is nightly-only) and list the 20 slowest here.
- [ ] **P1** Cut the full desktop suite from about 16 to under 10 minutes: merge tests that build the same fixture, shorten fixed sleeps and polling deadlines, and delete tests that newer ones cover. Never weaken what a kept test checks.
- [ ] **P2** Share one built fixture repository per test binary where tests only read it (clone once, copy per test), instead of running `git init` and commits in every test.
- [ ] **P2** `identity::stage_in_linked_worktree_respects_both_native_mutex_namespaces` can miss its 10 s queue deadline when core tests run in parallel; it passes alone. Make it independent of machine load.
