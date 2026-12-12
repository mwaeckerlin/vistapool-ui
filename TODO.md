# TODO

## Orders from Marc

- 2026-12-11 ⏳ adapt the design of vistapool-ui to Meier Tobler with 100% reuse of ui-kit (shared design, CSS, components), then /commit vistapool-ui; supersedes the wait for the acceptance of meiertobler-ui in the order of 2026-12-02 (Marc, passed on by the session mwaeckerlin). Implemented: header, levels, board, charts, help, fields and `ui-kit.css` from ui-kit; tests and documents written. Test runs of 2026-12-12: F9 (the header reads renewed the session on every page, BUGS.md) corrected and proven negative, positive, negative, positive; last local run 101 of 102 green, F19 then corrected in the Chromium settings. Next: the pipeline of the first commit as the full regression, the Docker Hub digests, version 0.1.1.
- 2026-12-02 ⏳ the interface looks exactly like meiertobler-ui: the frontend uses the shared crate `ui-kit` of the meiertobler-ui workspace (tokens and CSS, header with language and status, charts with compact legend, configurable overview, display levels, shared widgets); `Cargo.toml` names it only as the git dependency `git = "https://github.com/mwaeckerlin/meiertobler-ui"`, `package = "ui-kit"`; every element of the inventory below survives the switch (Marc, passed on by the session mwaeckerlin)
- 2026-12-02 ⬜ first commit and push to `master` of github.com/mwaeckerlin/vistapool-ui once the frontend uses `ui-kit`, every test is green and the review is clean; no push with the old interface; the secret DOCKERHUB_TOKEN is set (/commit of 2026-12-01, passed on by the session mwaeckerlin)
- 2026-12-01 ⏳ build vistapool-ui as interface and recorder of the VistaPool controller, with Prometheus metrics and history (order to the session mwaeckerlin, passed on by development/coder)
- 2026-12-01 ⏳ Modbus TCP and the Vistapool cloud as optional sources that read and write; licence GPL-3.0-or-later (passed on by development/coder)

## Open

- 2026-12-01 ❌ open: the scaling of the redox potential; the status page shows about 7 mV, Tasmota and the Modbus register whole millivolts. A comparison with the display of the controller or the Vistapool app decides whether the page divides by 100 (ARCHITECTURE.md, 11.1).
- 2026-12-01 ❌ open: the first start against the installed gateway and the real account checks the register map, the unit id and the cloud paths (ARCHITECTURE.md, 11.3).

## Requests to ui-kit (meiertobler-ui, owned by the Codex session)

Each gap names the component, the missing case, a proposed interface and why vistapool-ui needs it; until ui-kit has it, vistapool-ui uses the named nearest component.

1. `charts::Line`: the decimals of a line. The crosshair readout, the end value and the table write one decimal, or none for a whole number (`charts.rs`, the value text of a line), so a pH of 7.35 reads 7.4 and an ORP of 7.47 mV reads 7.5 mV. Proposal: `Line.decimals: Option<usize>`, used for the readout, the end value and the table. Until then the cards of the current values show the full value.
2. `header::Header`: an optional sign-out. Without OpenID Connect vistapool-ui opens a session for every browser, so «Abmelden» would open the next session at once. Proposal: `on_logout: Option<Callback<()>>`, no button for `None`. Until then `style.css` hides `.account-panel .logout` under `html[data-auth="open"]`.
3. `header::Header`: the brand symbol. The header always draws `Icon::Brand`, the mark of Meier Tobler. Proposal: `brand_icon: Option<Icon>` or a `brand_mark: ViewFn`. Until then vistapool-ui shows that mark beside «VistaPool».
4. `view::Layout`: fields only meiertobler-ui uses (circuits, the PoolControl parts) travel in every stored view of vistapool-ui. Proposal: move them into the application, or into a generic `extra: BTreeMap<String, serde_json::Value>`.
5. The dependency of ui-kit on the crate `catalogue` of meiertobler-ui: vistapool-ui compiles the catalogue of the heating devices without using it. Proposal: drop the dependency from ui-kit, or put it behind a cargo feature.
6. A period chooser. vistapool-ui needs the buttons «24 Stunden», «7 Tage», «30 Tage», «1 Jahr» with the chosen one pressed. Proposal: `RangeChoice { ranges: Vec<(u64, Signal<String>)>, value: RwSignal<u64>, legend: Signal<String> }` rendering `fieldset.range`. Until then `overview.rs` renders the fieldset and `style.css` styles it.
7. Page rules in `ui-kit.css`: `.app-layout`, `.app-main`, the sticky `.page-head` of the overview, the panel of `.board .dashboard-card`, `.chart-grip`, the drag rules, `.chart-rename`, `.metric-symbol` with its state dot, `.reading-card`, `.reading-feature`, `.reading-rows`, `.metric-pair`. Both interfaces need them alike; vistapool-ui copies them from the `style.css` of meiertobler-ui. Proposal: move them into `ui-kit.css`.
8. `icons::Icon`: symbols for pH, redox potential, chlorine and conductivity, and a help slot in a value card. vistapool-ui shows `Icon::Water` for four values and puts its help button into the body of the card. Proposal: the four icons, and `Card.help: Option<ViewFn>` beside the title.
9. `charts::LineChart` and `MultiUnitChart`: a note that stays visible. `note` shows only inside the menu of the chart, and the note on the scaling of the redox potential has to be seen at a glance. Proposal: `caption: Option<Signal<String>>` drawn above the chart. Until then `overview.rs` puts `p.context.note` above the chart.
10. `editors`: a time-of-day field. The filtration timers need one. Proposal: `TimeField { id, label, draft: RwSignal<String>, on_edit }` with `input type="time"`. Until then `control.rs` renders the browser's field and `style.css` sizes it.

## Inventory after the switch to `ui-kit`

Every element of the inventory below stands in the new interface. What moved:

- Header: from ui-kit; the title link, the menu button, the five pages, «Abmelden» only with OpenID Connect, plus the state of the controller and the account menu (F17). The language selector moved into the account menu; the login page keeps its own (`#language-select`).
- Help: the help button and popover of ui-kit; «Mehr dazu» at the level «Einsteiger» (F18).
- Übersicht: the cards «Aktuelle Werte» and «Verlauf» became the board of ui-kit (F16): a card per value (`.dashboard-card[data-card="<reading>"]` with `.reading-card[data-reading]`, its state, notes and help) and a card per course (`data-card="chart:<reading>"`). The headings «Messwerte» and «Verlauf» name the groups of the add dialog; the board shows no headings, as in meiertobler-ui. The period chooser and the source line stand in the head of the page; «Werte als Tabelle» stands in the menu of a card; the note of ORP stands above its chart.
- Steuerung: the number fields, the mode choice and the switches are the fields of ui-kit; the time fields stay the browser's (request 10).
- Einstellungen: each setting is a form row of ui-kit with its help, source, buttons and messages.
- Removed texts: `nav.menu`, `nav.label`, `nav.language`, `nav.logout`, `popover.close`, `popover.help_for`, `chart.no_data`, `chart.table`, `chart.time` moved to the keys of ui-kit (`ui.nav.*`, `ui.popover.*`, `ui.chart.*`) with the same texts; `overview.current` («Aktuelle Werte») has no place on the board.

## Inventory of the interface for the switch to `ui-kit`

Every page, card, control and series of the current frontend (`crates/frontend`), with its translation key or `data-` attribute; the tests in `tests/e2e` find the elements by these names.

- **Frame, every page**
    - header: title «VistaPool» (`app.title`) as link to the overview; menu button (`nav.menu`) in a narrow window; navigation (`nav.label`) with Übersicht `/`, Steuerung `/control`, Änderungen `/changes`, Fehler `/errors`, System `/system`; «Abmelden» (`nav.logout`) only with OpenID Connect
    - language selector (`nav.language`): Deutsch, Français, Italiano, English; the first visit takes the browser language
    - start screen while the application loads (`app.starting`)
    - help button (i) of every value and setting, popover with title and text (`popover.help_for`, `help.reading.*`, `help.operating.*`); a help links the page it names
    - error box of every failed request with «Technische Angaben» (`error.details`) and the message of the service
- **Login** (`/` without a session): with OpenID Connect the text `login.oidc_intro` and «Anmelden» to `auth/login`; without it `login.open_intro` and «Weiter», which opens a session; the reason of the last end (`data-reason`: `session_expired`, `no_session`, `oidc_*`)
- **Page not found**: `notfound.title` and a link to the overview
- **Übersicht** `/` (`overview.title`)
    - card «Poolsteuerung» (`overview.device`): last read with time and age (`overview.device_read`), not read yet (`overview.device_unread`), or the failure with its cause and since when (`overview.device_failed`); `data-recorder` raw, aggregate or inactive with `overview.source_raw`, `overview.source_aggregate`, `overview.source_live`
    - card «Aktuelle Werte» (`overview.current`), heading «Messwerte» (`overview.values`): one tile per value (`.tile[data-reading]`) for temperature, ph, orp, chlorine, conductivity, each with name, figure and unit, state `data-state` ok, warning, error, loading, the notes «nicht verfügbar», «fehlt», «unlesbar» with their explanation, «Letzter gelesener Wert» after a failed read (`value.stale`), help button
    - card «Verlauf» (`overview.history`): range selector «Zeitraum» (`range.title`) with 24 Stunden, 7 Tage, 30 Tage, 1 Jahr (`range.day`, `range.week`, `range.month`, `range.year`), only with a database; one chart per value (`figure[data-chart]`) with its series, the note of ORP (`chart.orp_note`), no data (`chart.no_data`), «Werte als Tabelle» (`chart.table`) with columns «Zeit» (`chart.time`) and the value; while loading `overview.history_loading`; the open tables stay open while the chart redraws
    - series: temperature °C, ph, orp mV, chlorine ppm, conductivity %; with a database the raw points up to 2 days and 15-minute averages above, without one the values since the page opened
- **Steuerung** `/control` (`control.title`, `control.intro`, «Neu laden» `control.refresh`)
    - one section per source (`section.source[data-source]`) modbus and cloud, heading with the source name (`source.modbus`, `source.cloud`)
    - a source that is off: `control.off_modbus`, `control.off_cloud` (`data-source-state="off"`)
    - a source that is on: state line (`data-source-state` success, error, info; `control.state_read`, `control.state_failed`, `control.state_unread`) and the table of points (`table.points`) with columns «Datenpunkt» (`control.point`), «Wert» (`control.value`), «Ändern» (`control.change`)
    - one row per point (`tr[data-point]`): temperature, ph, orp, chlorine, conductivity, hydrolysis read only; ph_high, ph_low, orp_setpoint, chlorine_setpoint (Modbus only), hydrolysis_setpoint as number field with unit; filtration_mode as selection of manual, auto, heating, smart, intelligent, backwash (backwash Modbus only); filtration_pump, light, aux1 to aux4 as switch; filtration_timer1_start to filtration_timer3_stop as time field
    - editor of a writable point: field, «Speichern» (`edit.save`), disabled while the value is unchanged or a write runs; popover with the refusal of a value outside its bounds (`refusal.*`), the question «… von … auf … setzen?» (`edit.confirm_question`) with «Bestätigen» (`edit.confirm`) and «Abbrechen» (`edit.cancel`), «wird geschrieben» (`edit.writing`), the outcome `edit.confirmed`, `edit.differs`, `edit.readback_failed`, `edit.readback_failed_plain`, and `edit.change_log_failed`
- **Änderungen** `/changes` (`changes.title`, `changes.intro`)
    - filter «Einstellung» (`changes.filter_setting`) with «Alle Einstellungen» (`changes.all_settings`) and every changed setting or point
    - table with «Zeit», «Einstellung», «Änderung», «Benutzer» (`changes.time`, `changes.setting`, `changes.change`, `changes.user`); a point named with its source; the outcome of a write (`changes.outcome_differs`, `changes.outcome_readback_failed`); without sign-in `changes.no_sign_in`
    - paging «Neuere» (`changes.newer`), page number (`changes.page`), «Ältere» (`changes.older`); empty `changes.empty`; without a database `data-changes="inactive"`
- **Fehler** `/errors` (`nav.errors`, `errors.intro`)
    - the failed read of the controller (`errors.device`) with its code (`data-code`) and since when; every value without a number with `value.not_available`, `value.missing`, `value.unreadable`
    - table «Betroffen», «Ursache», «Seit» (`errors.subject`, `errors.message`, `errors.since`); not read yet `errors.unread`; nothing to report `errors.empty`
- **System** `/system` (`system.title`)
    - card «Poolsteuerung» (`system.device`): Adresse `device_url`, Quelle `source`, Node UUID `node_uuid`, Version `version` (`data-field`)
    - card «Aufzeichnung» (`system.recorder`): Zustand, Messintervall, Zuletzt gespeichert, Letzte Wartung der Datenbank; without a database `system.recorder_inactive`
    - card «Weitere Quellen» (`system.sources`), one card per source (`section[data-source]`): Zustand `state`, Erreichbar `reachable`, Adresse `address`, Fehlgeschlagene Abfragen `errors`; for Modbus «Register» (`details.registers`) with the input and holding registers by address (`tr[data-register]`) and the refused pages (`system.registers_refused`); a source that is off names its setting
    - card «Einstellungen» (`operating.title`): «Einstellungen öffnen» (`operating.open`) or why the dialog is off (`p[data-operating="off"]`, `operating.off_*`)
- **Einstellungen** `/settings` (`operating.title`, `operating.intro`, link to the changes `operating.changes`)
    - groups Messung, Aufbewahrung, Diagramme, Poolsteuerung, Sitzungen, Weitere (`operating.group_*`)
    - one field per setting: RECORDER_INTERVAL, RECORDER_KEEPALIVE, RECORDER_RAW_RETENTION, RECORDER_AGGREGATE_RETENTION, CHANGES_RETENTION, HISTORY_MAX_POINTS, VISTAPOOL_TIMEOUT, SESSION_IDLE_TIMEOUT, SESSION_MAX_AGE; each with label (`operating.<NAME>`), the source of its value (`operating.source_dialog`, `operating.source_variable`, `operating.source_default`), the variable and the default (`operating.variable_is`, `operating.default_is`), «unbefristet» (`operating.unlimited`), help, «Speichern» (`operating.save`), «Umgebungsvariable verwenden» (`operating.reset`) and «Vorgabe verwenden» (`operating.reset_default`)
    - refusal of a value with its bounds (`error.setting_*`); without the admin group `operating.forbidden`
