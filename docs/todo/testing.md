# Testing: speed and size

Smoke is done: about 225 tests in under 60 s ([../testing.md](../testing.md#time-budget)). What is left is the slow tier.

- [ ] **P2** Slow tier: about 280 end-to-end Git scenarios, about 40 minutes single-threaded. Merge tests that build the same fixture, share one built fixture repository per binary where tests only read it, and run it in parallel once deadlines allow. Never weaken what a kept test checks.
- [ ] **P2** `identity::stage_in_linked_worktree_respects_both_native_mutex_namespaces` can miss its 10 s queue deadline under parallel load; it passes alone. So does `history_cache::tests::automatic_fetch_updates_an_evicted_repository_without_preloading_inactive_history` ("automatic local fetch did not finish").
- [ ] **P2** Many desktop tests assert while an egui frame is alive; a failure there aborts the run instead of reporting (see the testing rule). Fix them as they are touched.
