# Platform and accessibility

- [ ] (hardware) **P2** Real-hardware check of high contrast (Aquatic, Desert) and a 100%↔150% monitor move. Headless: the slow `accessibility_audit_tests` fails on unnamed controls, `contrast_tests` checks 4.5:1 text and 3:1 icons under simulated high contrast (`Test-Screenshots.ps1 -Filter hc`), and maximized windows follow their monitor (0.75.0).
- [ ] (hardware) **P2** Windows 10 22H2 on a real machine (testers may use it): static audit passed (0.76.0), run [the checklist](../evidence/windows10-22h2-checklist.md).
