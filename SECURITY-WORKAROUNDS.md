# Security workarounds

## paste

SECURITY-WORKAROUND: RUSTSEC-2024-0436, paste 1.0.15, reviewed 2026-12-01, next review 2026-12-31.

The [RustSec advisory](https://rustsec.org/advisories/RUSTSEC-2024-0436) marks `paste` as unmaintained and lists no patched release. Leptos 0.8 depends on its compile-time macro through `either_of`, `leptos`, `reactive_graph`, `reactive_stores` and `tachys`; the macro does not run in the service or browser.

The [`paste` replacement in `lib-rust`](https://github.com/mwaeckerlin/lib-rust/tree/v0.1.9/vendor/paste) contains the `pastey` 0.2.3 fork under the package and library name `paste`, version `1.0.15+pastey.0.2.3`. RustSec lists the fork as a possible drop-in replacement. The vendored adaptation changes its name and version, and the root `Cargo.toml` selects it with `[patch.crates-io]`.

Remove the application's patch when the Leptos release the project uses no longer depends on `paste`. The documentation test fails after the review date until this workaround has been checked again.

Sources: [RustSec advisory](https://rustsec.org/advisories/RUSTSEC-2024-0436), the root `Cargo.toml` and `Cargo.lock`.
