# Tests

Reader: the developer of vistapool-ui. Every feature of [FEATURES.md](FEATURES.md) has its tests here, each with its execution ID of `tests/run.mjs`.

## Running

`npm run check:frontend` checks the frontend against the exact shared UI kit revision in `Cargo.lock`.

```sh
npm test
```

`npm test` runs the inventory of `tests/run.mjs` and records each result in `artifacts/journal.json`, bound to the contents of the test's input files. A later call runs only the tests without a pass on their current inputs; the documentation check and the dependency audits run on every call. `npm run test:list` lists positions, IDs, states and prerequisites. `node tests/run.mjs --from '<id|position>' --to '<id|position>'` selects a range, `--only '<prefix>'` a group (repeatable), `--force` reruns every selected test, `--repeat '<n>'` repeats each selected browser test.

The image, store and browser groups build the images under private tags of the checkout and start `tests/compose.yml` under a project of the run, with owner and run labels on every container, volume and network. The cleanup removes exactly what the run created, also after SIGINT or SIGTERM; `npm run test:clean` removes a stack an interrupted run left. One lock in `artifacts/run.lock` protects the checkout.

Prerequisites: `image:build` for `image:contract`, `store:*` and every `e2e:*` test. Browser tests run in Chromium and Firefox, each with its own ID `e2e:<browser>:<file>:<title>`. The browser tests share one fake controller, which each test resets first, and run one at a time; the history test has a controller of its own.

The test `F8 the metrics listener answers …` writes the exposition it scraped to `tests/fixtures/metrics-exposition.txt` in Chromium, only when its series differ from the stored file, so new sample values alone leave the file unchanged. The metrics tests wait for a read that started after the reset of the fake before they compare values.

## e2e frontend

- **F1** `tests/e2e/overview.spec.ts` › F1 F2 the overview shows the values of the stored status page: the stored page gives 28.2 °C, 7.00, 7.47 mV and «nicht verfügbar» twice; every request the fake received is a GET of its root
- **F1** `tests/e2e/overview.spec.ts` › F1 F2 a changed value, a missing row and a text reach the cards at the next read: `&deg;`, a decimal comma, a removed row («fehlt») and a text («unlesbar», error marker)
- **F1**, **F13** `tests/e2e/metrics.spec.ts` › F1 F13 the service only reads the controller: one GET of its root per read, never a write
- **F2** `tests/e2e/overview.spec.ts` › F1 F2 the overview shows local readings and supplements them from other sources; F1 F2 unavailable measurements disappear and return after the next successful read: the cards and charts, and live availability on the System page
- **F2** `tests/e2e/overview.spec.ts` › F2 every text of the overview reads in German and nothing scrolls sideways at 400 px: no missing key, no horizontal overflow, narrow drawings
- **F3** `tests/e2e/overview.spec.ts` › F3 F4 the recorded history draws a chart per value for every period: four preset periods, earlier and later navigation, a custom range sent to the recorder, selected-period extrema, one line per available measurement, matching chart offsets for pH and redox, and the chart table
- **F3** `tests/e2e/overview.spec.ts` › F3 without a database the charts show the values read since the page opened: no period buttons, an unavailable chart is hidden, a line appears after a changed value
- **F4** `tests/e2e/overview.spec.ts` › F3 F4 the recorded history draws a chart per value for every period: the recorded values of MariaDB reach the chart
- **F5** `tests/e2e/failures.spec.ts` › F5 a controller that does not answer is named in the overview status menu and on the errors page (`device_unreachable`). The overview keeps the message in the header and the errors page opens directly on its entries.
- **F5** `tests/e2e/failures.spec.ts` › F5 a failed read (device_status / device_timeout / device_unreadable) keeps the last values and explains their state in the reading diagnostic. The header status menu names the cause and the status returns to normal after reset.
- **F5** `tests/e2e/failures.spec.ts` › F5 the errors page lists unreadable measurements, omits absent sensors and clears resolved errors on the open page.
- **F6** `tests/e2e/settings.spec.ts` › F6 the settings stand in their groups, each with its source and its help. Checks the account menu link, groups and fields by name and order, current values, the placeholder «unbefristet» and the help popover.
- **F6**, **F7** `tests/e2e/settings.spec.ts` › F6 F7 a saved value applies, enters the change log without a user and returns to the variable. Presses Enter to save, checks the source and default, follows the account menu link to the log, checks «15m → 20m» and «ohne Anmeldung», and resets with «Vorgabe verwenden».
- **F6** `tests/e2e/settings.spec.ts` › F6 a value outside its bounds is refused with its reason and changes nothing. Leaving the field saves the draft and shows the refusal for a value above the maximum or invalid duration. A request without the CSRF token returns 403.
- **F6** `tests/e2e/settings.spec.ts` › F6 edits made while a setting saves are applied in order and survive reload. Holds the first real save response while editing two fields, then checks the write order and both values after reload.
- **F6** `tests/e2e/settings.spec.ts` › F6 with SETTINGS_DIALOG off only the variables apply. Checks the reason on the settings page and the API response `settings_dialog_off`.
- **F6**, **F7** `tests/e2e/settings.spec.ts` › F6 F7 without a database the settings and the change log say why they are off
- **F6**, **F7**, **F9** `tests/e2e/oidc.spec.ts` › F6 F7 F9 only OIDC_ADMIN_GROUP changes the settings, and the change log names the user. The fields are read-only for home-user and the API refuses their write. An edit by admin-user saves after a pause and the log names admin-user.
- **F8** `tests/e2e/metrics.spec.ts` › F8 the metrics listener answers only with the token and names every value of the status page: 401 without and with a wrong token, the content type, every family with HELP before TYPE, the values of the stored page, `vistapool_reading_missing`, no exposition on the interface port; writes `tests/fixtures/metrics-exposition.txt`
- **F8** `tests/e2e/metrics.spec.ts` › F8 a failed read clears the values, counts its reason and tells whether the controller answered: status 500 counts `http` with reachable 1, a timeout counts `timeout` with reachable 0, the values return after the reset
- **F9** `tests/e2e/oidc.spec.ts` › F9 without a session VistaPool opens the identity provider directly: data APIs answer 401
- **F9** `tests/e2e/oidc.spec.ts` › F9 an existing provider session opens the original VistaPool address: the browser returns to the same path, query and fragment
- **F9** `tests/e2e/oidc.spec.ts` › F9 a member of the group Home signs in below the base path and sees the values: the cookie `HttpOnly`, `SameSite=Strict`, path `/vistapool/`
- **F9** `tests/e2e/oidc.spec.ts` › F9 the service refuses a user outside the group Home: `oidc_group`
- **F9** `tests/e2e/oidc.spec.ts` › F9 a tampered state is refused: `oidc_state`
- **F9** `tests/e2e/oidc.spec.ts` › F9 logout starts SSO and an active provider session returns to the dashboard: the browser opens the dashboard with a new application session
- **F9** `tests/e2e/oidc.spec.ts` › F9 logout without a provider session opens Keycloak directly: the identity provider asks for credentials and the application session endpoint returns 401
- **F15** `tests/e2e/control.spec.ts` › F15 cloud measurements reach the overview without a Wi-Fi module: cloud-only measurements, healthy status and the cloud address on System
- **F9** `tests/e2e/pages.spec.ts` › F9 without OpenID Connect an expired session shows the reason and continues with a new one: the variant `idle` with an idle timeout of 3s, the system page left open while its header reads the state of the controller, the reason shown by the page within 30s, the service answering `session_expired`, and «Weiter» drawing the same page again in a new session
- **F10** `tests/e2e/pages.spec.ts` › F10 the browser language fr-CH / it-CH / en-GB picks its language, and the selector switches to German and back: the name of a card, the selector of the account menu
- **F11** `tests/e2e/pages.spec.ts` › F11 the help of a value explains it, and the help of ORP names the open scaling: two paragraphs, the close button, the link to the settings
- **F11** `tests/e2e/settings.spec.ts` › F6 the settings stand in their groups …: the help of a setting
- **F12** `tests/e2e/pages.spec.ts` › F12 the system page names the controller, its source and the recording: address, source, node UUID of the stored page, version, recording state
- **F12**, **F14** `tests/e2e/pages.spec.ts` › F12 F14 the system page names whether each source answers and lists every register of the gateway. Checks both source states, all gateway registers and a WebSocket update that replaces a Modbus value while its register list stays open.
- **F12**, **F14**, **F15** `tests/e2e/control.spec.ts` › F14 F15 the system page names the state of both sources, shows their configured addresses and displays «Nicht eingerichtet» when a source is off.
- **F14**, **F15** `tests/e2e/control.spec.ts` › F14 F15 the page names the values both sources read. Checks the measurements, controls, unavailable modules and a live Modbus setpoint update independent of the cloud value.
- **F14** `tests/e2e/control.spec.ts` › F14 a Modbus write asks for confirmation, is read back and enters the change log: a decimal comma, the confirmation, the read-back 7.40, the register 740, the writes value, EEPROM, apply, the log entry with source, values and user
- **F14** `tests/e2e/control.spec.ts` › F14 a Modbus write of a filtration time keeps the other end of the timer: start 09:00 and the interval up to the unchanged end
- **F15** `tests/e2e/control.spec.ts` › F15 a cloud write switches the light with the branch of the pool document: the command `WRP` with gateway, pool and the changed branch `light`
- **F14**, **F15** `tests/e2e/control.spec.ts` › F14 F15 a value outside its bounds is refused before anything is sent
- **F14**, **F15** `tests/e2e/control.spec.ts` › F14 F15 a write is refused while its source is off. Checks that `/control` redirects to System and its navigation entry is absent, both sources show «Nicht eingerichtet» and the API refuses writes before they reach a source.
- **F8**, **F14**, **F15** `tests/e2e/metrics.spec.ts` › F8 the metrics listener answers …: both sources on, reachable, read, with their error counters; F12 F14 F15 a source that fails is named in its metrics and on the system page with its cause: a Modbus exception counts `rejected`, a refused cloud login `unauthorized`; the system page names each source with its refusal and the exception, never the controller
- **F16** `tests/e2e/design.spec.ts` › F16 a card is removed, an own chart is added and a removed card comes back, and the board stays so: removes and restores a card, plots water temperature and pH in separate bands, uses the first reading as the scatter plot's horizontal axis, shows the sum in the footer and as the large value, and verifies the saved settings after reload
- **F16** `tests/e2e/overview.spec.ts` checks that a new name entered in a legend appears on the System page after reloading and that clearing it restores the default across views.
- **F3**, **F16** `tests/e2e/design.spec.ts` › F3 F16 a chart of a card shows its readings and its values as a table: the menu of the card with «Bearbeiten» and «Werte als Tabelle», closed by Escape
- **F17** `tests/e2e/design.spec.ts` › F17 the header names the pages, the state of the pool controller and the account. Checks the decoded logo and favicon, named navigation icons at wide and compact widths, «Keine Störung» for a healthy controller, the System link in the status menu and the account destinations.
- **F17** `tests/e2e/design.spec.ts` › F17 a controller that does not answer turns the state in the header to an error
- **F17** `tests/e2e/design.spec.ts` opens the account menu at wide and narrow widths without a configured control source, checks the icons and follows each profile destination.
- **F17**, **F9** `tests/e2e/startup.spec.ts` holds WebAssembly on a narrow OIDC deep link, then checks the shared startup screen, pool icon and transition to the identity provider. A failed download offers a retry at the original address. With Modbus configured, the first header render shows «Steuerung» as soon as the service provides the current state.
- **F17**, **F9** `tests/e2e/oidc.spec.ts` › F9 a member of the group Home signs in …: the user in the account button. Both F9 logout tests use «Abmelden» in the account menu.
- **F18** `tests/e2e/design.spec.ts` › F18 the level sets the cards of the overview, the help and the settings in the menu: the ten cards of «Standard», the four of «Einsteiger», the brief help with «Mehr dazu», «Einstellungen» among the pages at «Profi», the level after a reload
- **F19** `tests/e2e/design.spec.ts` › F19 the shared elements look as ui-kit draws them, in Chromium and in Firefox. Checks that `ui-kit.css` is served and linked, and that the header, card controls, reading value, reading help and period date keep their computed styles without the VistaPool stylesheet. Compares the header dimensions, layout and screenshot with reduced motion and the same compositing in both captures.

## e2e backend/API

- **F1**, **F8** `crates/server/tests/listener.rs` › a_round_reads_the_page_with_one_get_and_the_metrics_name_its_values: one GET of `/`, the values in the exposition, no request per scrape, 404 for other paths (ID `rust:unit`)
- **F8** `crates/server/tests/listener.rs` › the_metrics_demand_the_token_and_the_interface_port_serves_none: 401 without and with a wrong token, the token never in the answer, no exposition on port 8080 with and without `BASE_PATH` (ID `rust:unit`)
- **F8** `crates/server/tests/listener.rs` › an_empty_token_file_stops_the_start (ID `rust:unit`)
- **F5** `crates/server/tests/listener.rs` › a_failed_read_keeps_the_last_page_and_names_the_failure (ID `rust:unit`)
- **F14**, **F15** `crates/server/tests/listener.rs` › both_optional_sources_read_the_pool_and_write_a_point_with_its_read_back: both sources against the in-process fakes, a Modbus setpoint and relay, a cloud light, the chlorine setpoint the cloud lacks, a value outside its bounds, a write without the session token, the source metrics (ID `rust:unit`)
- **F14**, **F15** `crates/server/tests/listener.rs` › a_write_through_a_source_that_is_off_is_refused (ID `rust:unit`)
- **F14** `crates/server/tests/listener.rs` › a_page_the_controller_refuses_is_left_out_unless_it_holds_points: the fake without the MISC page gives the values and names 0x0600 as refused; a refused setpoint page fails the read (ID `rust:unit`)
- **F14**, **F15** `crates/server/tests/listener.rs` › a_refused_cloud_login_and_a_failing_gateway_are_named: a Modbus exception, a refused login, a gateway that never answers (ID `rust:unit`); the cloud fake takes a login or a token renewal only with the web key `VISTAPOOL_CLOUD_API_KEY` names, so every cloud case of the suite also checks that the key reaches both

## contract/data-flow

- **F4** `crates/server/tests/store.rs` › only_changes_and_the_keepalive_are_stored: change-only storage, a missing value as a change, the keepalive, the held raw points (IDs `store:postgres`, `store:mariadb`, `store:mysql`)
- **F4** `crates/server/tests/store.rs` › the_maintenance_aggregates_and_applies_the_retentions: aggregates, unlimited by default, both retentions
- **F6**, **F7** `crates/server/tests/store.rs` › the_settings_dialog_keeps_its_values_and_logs_each_change_with_its_user: stored and removed values, the user, a NUL character in a user name, the filter, the change retention
- **F4** `crates/server/tests/store.rs` › the_data_survive_a_new_connection: the last stored values are read at the start
- **F7**, **F14**, **F15** `crates/server/tests/store.rs` › a_write_to_a_source_enters_the_log_with_its_values_and_its_outcome: JSON values, outcome, value sent, the filter of a point

## image/compose contract

- **F13** `tests/run.mjs` › image:contract: not root, the entrypoint, no shell, the page on 8080 with its security headers, no answer on the published port 8619 without `METRICS_PORT`, the start log names the missing sign-in, the missing database and the controller
- **F13** `tests/run.mjs` › compose: every service of the test stack carries the owner labels and drops every capability, every built image is a tag of the checkout, the sample publishes 127.0.0.1:8743 and reads `http://vista-pool.home.arpa`, runs no service as root, keeps no capability and passes no password in a variable

## unit backend

- **F1** `crates/readings/src/lib.rs` › the_stored_page_of_the_controller, a_missing_row_an_entity_and_an_unknown_row, a_text_or_a_foreign_unit_is_unreadable, a_page_without_a_known_row_is_no_status_page, numbers_and_entities (ID `rust:unit`)
- **F3**, **F4** `crates/readings/src/graphs.rs` › a_stored_value_holds_until_the_next_one_within_keepalive_and_one_interval
- **F1**, **F5** `crates/server/src/source.rs` › one_get_of_the_root_reads_the_page, every_failure_is_classified
- **F6** `crates/server/src/operating.rs` › dialog_before_variable_before_default, every_retention_and_session_limit_is_unlimited_by_default, the_bounds_of_every_kind, a_session_limit_from_the_environment_may_be_seconds_and_from_the_dialog_a_minute, the_session_limits_keep_their_order, a_stored_value_that_no_longer_fits_the_variables_does_not_stop_the_start
- **F13** `crates/server/src/settings.rs` › the_defaults, durations, the_device_address_is_http_or_https_and_never_named_by_its_value, the_metrics_port_is_off_by_default_and_never_the_port_of_the_interface, base_path_and_cookie, oidc_needs_its_settings, the_database_is_named_like_in_the_other_projects
- **F8** `crates/server/src/metrics.rs` › every_family_has_help_and_type_once_before_its_samples, a_failed_read_clears_the_values_and_counts_its_reason, label_values_are_escaped
- **F4** `crates/server/src/recorder.rs` › placeholders_per_dialect, long_series_are_thinned, a_page_gives_a_sample_of_every_series, secrets_lose_their_line_end
- **F9** `crates/server/src/session.rs` › session_lifecycle, idle_and_absolute_timeouts, a_peek_finds_the_session_and_leaves_the_idle_timeout_running; `crates/server/src/oidc.rs` › pkce_challenge_of_rfc_7636, the_admin_group_decides_who_may_change_the_settings, issuers_compare_without_trailing_slash, hmac_is_never_accepted, pending_sign_ins_are_bounded, error_codes_reach_the_login_page; `crates/server/src/app.rs` › tokens_compare_in_constant_time_and_exactly
- **F1** `crates/fake/src/lib.rs` › the_stored_page_renders_to_itself
- **F14** `crates/fake/src/modbus.rs` › reads_writes_exceptions_and_the_relays; **F15** `crates/fake/src/cloud.rs` › a_document_encodes_as_firestore_fields_and_a_change_merges_into_it
- **F14** `crates/server/src/modbus.rs` › a_request_carries_the_header_of_modbus_tcp, the_registers_give_the_values_with_their_scaling, every_read_stays_within_the_limit_of_the_firmware, the_timer_blocks_of_the_round_hold_the_written_timers, a_read_carries_every_register_by_its_address, only_a_page_without_points_may_be_refused; `crates/server/src/error.rs` › a_failure_of_an_optional_source_names_the_source_and_keeps_its_detail
- **F15** `crates/server/src/cloud.rs` › a_firestore_document_reads_as_plain_json, a_pool_document_gives_the_values_with_their_scaling, a_write_sends_the_branch_of_its_path
- **F14**, **F15** `crates/readings/src/points.rs` › every_key_is_unique_and_found, values_are_checked_and_canonical; `crates/server/src/control.rs` › a_point_of_a_source_is_a_setting_of_the_change_log, a_failed_read_counts_its_reason_and_keeps_the_values
- **F8** `crates/server/src/metrics.rs` › an_optional_source_names_whether_it_is_on_reachable_and_failing
- **F14**, **F15** `crates/server/src/settings.rs` › the_optional_sources_are_off_until_their_settings_are_set: a gateway address with a port, a scheme or a leading hyphen stops the start; the cloud files without `VISTAPOOL_CLOUD_API_KEY`, or with an empty one, stop the start with the name of the variable, and a set key reaches the settings trimmed

## unit frontend

- **F10**, **F11** `crates/i18n/src/lib.rs` › every_token_of_a_text_leads_to_a_page_of_the_interface, every_language_has_the_same_keys_no_empty_text_and_the_same_placeholders, interface_texts_differ_between_languages, numbers_and_formats (ID `rust:unit`)
- **F10**, **F19** `crates/frontend/src/state.rs` › every_text_of_ui_kit_stands_in_every_language, every_language_of_the_dictionaries_is_offered_with_its_own_name (ID `rust:unit`)
- **F16**, **F18** `crates/frontend/src/overview.rs` › f16_a_beginner_starts_with_three_values_and_the_chart_of_the_water_temperature, f16_every_card_key_names_a_reading (ID `rust:unit`)
- **F10** `tests/i18n.mjs` › every key the frontend uses, every error code, sign-in reason, value, setting and source has a text in every language; no ß (ID `i18n`)

## security

- **F13** `tests/run.mjs` › audit:npm and audit:cargo: `npm audit` and `cargo audit --deny warnings`
- **F13** `tests/docs.mjs` › every setting and every metric in the README, every feature with a test, the version in CHANGELOG and Cargo.toml, the review date of every security workaround (ID `docs`)
- **F13** `tests/cause.test.mjs` and `tests/runner.test.mjs` › the failure cause of a store run; the inventory of the runner with both browsers (ID `runner`)
