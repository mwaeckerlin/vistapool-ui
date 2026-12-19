# Bugs

Reader: the developer of vistapool-ui. Every found defect with its regression test.

- **2026-12-15, F16 F17:** An incompatible update to the shared UI kit stopped the VistaPool build. VistaPool uses the compatible kit revision and configures the logo through its brand stylesheet. The locked frontend check covers compilation and the F17 browser test verifies the logo and favicon.

- **2026-12-15, F3 F4:** An extra paragraph above the redox chart moved it down relative to the pH chart. Both use the shared chart layout. Regression test: `tests/e2e/overview.spec.ts` compares the chart offset in the two cards.

- **2026-12-15, F1 F2 F5:** The recorder only used the local status page for the overview, history and controller status. The recorder now merges the readings of configured sources. The overview hides measurements without data, and the System page lists their availability. Regression tests: `tests/e2e/control.spec.ts` for cloud-only and concurrent sources, and `tests/e2e/overview.spec.ts` for disappearing and returning measurements.

- **2026-12-12, F9: the header kept every open page signed in.** The header of ui-kit reads the state of the controller on every page, and each read renewed the session, so `SESSION_IDLE_TIMEOUT` never ended the session of an open page and the page never showed «Ihre Sitzung ist abgelaufen.». Fix: on a page other than the overview the header reads `/api/current?renew=false`, which checks the session without renewing it (`Sessions::peek`). Tests: `tests/e2e/pages.spec.ts` › F9 without OpenID Connect an expired session shows the reason and continues with a new one; `crates/server/src/session.rs` › a_peek_finds_the_session_and_leaves_the_idle_timeout_running.

- **F7 Shared change-log rendering.** Rows borrowed the change record while the shared table needed owned values. The frontend build checks that the row receives owned data. The settings and change-log browser test checks that saved changes still appear.
