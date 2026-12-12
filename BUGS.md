# Bugs

Reader: the developer of vistapool-ui. Every found defect with its regression test.

- **2026-12-12, F9: the header kept every open page signed in.** The header of ui-kit reads the state of the controller on every page, and each read renewed the session, so `SESSION_IDLE_TIMEOUT` never ended the session of an open page and the page never showed «Ihre Sitzung ist abgelaufen.». Fix: on a page other than the overview the header reads `/api/current?renew=false`, which checks the session without renewing it (`Sessions::peek`). Tests: `tests/e2e/pages.spec.ts` › F9 without OpenID Connect an expired session shows the reason and continues with a new one; `crates/server/src/session.rs` › a_peek_finds_the_session_and_leaves_the_idle_timeout_running.
