# Architecture of vistapool-ui

Reader: developers and operators of vistapool-ui. The document follows arc42.

## 1. Introduction and Goals

vistapool-ui shows the values of a Sugar Valley / Hayward VistaPool pool controller, records their history and exports them to Prometheus, in the style and with the mechanisms of meiertobler-ui. The user story is the requirements overview; it stands in [FEATURES.md](FEATURES.md#user-story).

Quality goals, in their order:

1. **Deliberate writes.** The status page is only read. A write goes through an optional source only, after a check of its bounds and a confirmation, and is read back and logged.
2. **Robust reading.** A changed, missing or failed value is named, never shown as a number it is not.
3. **Same as meiertobler-ui.** The same design tokens, sign-in, database variables, recorder, settings dialog, change log and write pattern.

## 2. Architecture Constraints

- The controller's Wi-Fi module offers a status page at `/` and nothing else that answers: `/api`, `/status` and `/json` answer 404, the Modbus TCP port 502 refuses connections (measured 2026-12-01).
- The deployment runs in the Docker Swarm stack `home` behind Traefik, with Authentik as identity provider and the group `Home`; Prometheus scrapes the metrics listener and Grafana queries Prometheus.
- The image builds from `mwaeckerlin/very-base` and runs on `mwaeckerlin/scratch` without a shell, as an unprivileged user.
- The Modbus port of the controller is its RS485 bus on the EXTERNAL connector; a gateway (planned: Waveshare RS485 to Ethernet POE (B), `vista-pool-modbus.home.arpa`) makes it Modbus TCP. The cloud is Hayward's Firebase project `hayward-europe`.
- The project is licensed under the GPL, version 3 or later.

## 3. Context and Scope

![Context](context.svg)

<details>
<summary>PlantUML</summary>

```plantuml
@startuml context
left to right direction
actor "Pool owner" as user
rectangle "Home network" {
  node "VistaPool Wi-Fi module" as module
  node "RS485 gateway (optional)" as gateway
  rectangle "vistapool-ui" as ui
  database "PostgreSQL / MariaDB / MySQL" as db
  rectangle "Prometheus" as prometheus
  rectangle "Grafana" as grafana
  rectangle "Authentik" as idp
}
cloud "Vistapool cloud (optional)" as vcloud
user --> ui : browser, HTTPS through Traefik
ui --> module : GET / (status page)
ui --> gateway : Modbus TCP
ui --> vcloud : Firebase, Firestore, sendPoolCommand
ui --> db : history, settings, change log
ui --> idp : OpenID Connect
prometheus --> ui : GET /metrics (port 8619)
grafana --> prometheus : queries
@enduml
```

</details>

| Partner | Interface | Direction |
| --- | --- | --- |
| VistaPool Wi-Fi module | HTTP `GET /`, the HTML page «Pool status» | read |
| RS485 gateway, optional | Modbus TCP, functions 0x03, 0x04, 0x10 | read and write |
| Vistapool cloud, optional | Firebase login, Firestore REST documents, cloud function `sendPoolCommand` | read and write |
| Database | SQL through sqlx: PostgreSQL, MariaDB, MySQL | read and write |
| Identity provider | OpenID Connect authorization code flow with PKCE | sign-in |
| Prometheus | `GET /metrics` on `METRICS_PORT`, text format 0.0.4 | scraped |
| Browser | the interface and its JSON API below `BASE_PATH` | served |

## 4. Solution Strategy

- One Rust service (axum) serves the interface, reads the controller and records; the browser application is Leptos compiled to WebAssembly and embedded in the binary, as in meiertobler-ui.
- One reader: the recorder task polls the configured sources once per `RECORDER_INTERVAL`, with or without a database, and keeps the last results in memory. The pages and the metrics show those results; no page view and no scrape reaches the controller.
- Two interfaces: `Source` for the status page, which only reads, and `ControlSource` for the optional sources, which read and write the points of `readings::points`. A write follows the pattern of meiertobler-ui's device writes: check, confirmation in the browser, write, read-back, change log with user and outcome.

## 5. Building Block View

![Building blocks](building-blocks.svg)

<details>
<summary>PlantUML</summary>

```plantuml
@startuml building-blocks
package "vistapool-ui (Rust workspace)" {
  component "fake" as fake
  component "frontend (WebAssembly)" as frontend
  component "server" as server
  component "i18n" as i18n
  component "readings" as readings
}
package "Sugar Valley / Hayward" {
  component "Wi-Fi module" as module
  component "Vistapool cloud" as vcloud
}
package "Waveshare" {
  component "RS485 gateway" as gateway
}
package "meiertobler-ui" {
  component "ui-kit" as kit
}
frontend -down-> i18n
frontend -down-> readings
frontend -up-> kit : components, ui-kit.css
server -down-> readings : parse status page, points, hold rules
fake .up.> readings : serves the stored page
server -down-> module : Source: LocalPage
server -down-> gateway : ControlSource: ModbusSource
server -down-> vcloud : ControlSource: CloudSource
frontend -[hidden]right-> server
@enduml
```

</details>

| Block | Responsibility |
| --- | --- |
| `readings` | The five values of the status page (`Kind`), its parser (`parse_status_page`), the points of the optional sources with their bounds (`points`), and the hold, bucket and chart rules of the history (`graphs`). |
| `i18n` | The texts in German, French, Italian and English, the texts of ui-kit (`ui.*`) among them, and number formats. |
| `server` | `settings` (environment), `operating` (settings dialog), `source` (`Source`, `LocalPage`), `control` (`ControlSource`, read state, write with read-back), `modbus` (Modbus TCP client and register map), `cloud` (Firebase login, Firestore documents, commands), `recorder` (reads, store, maintenance), `app` (HTTP API, sessions, assets), `oidc`, `metrics`, `session`, `error`. |
| `frontend` | The pages: overview, control, changes, errors, system, settings, login. `status` reads the state of the controller for the header and the cards, `userview` keeps the level and the arrangement in the browser, `overview` gives the board its cards and charts. |
| `ui-kit` | The library of meiertobler-ui, a git dependency: header, levels, board, charts, help, popovers, fields, number and date formats, and `ui-kit.css`. vistapool-ui changes nothing in it. |
| `fake` | The test controller: the stored status page and its variants, a Modbus TCP gateway with the register map, a cloud with login, documents and commands; each logs what it receives. |

## 6. Runtime View

### 6.1 Read round

![Read round](read-round.svg)

<details>
<summary>PlantUML</summary>

```plantuml
@startuml read-round
participant "recorder" as r
participant "LocalPage" as s
participant "Wi-Fi module" as m
participant "AppState.current" as c
database "Store" as db
r -> s : read()
s -> m : GET /
m --> s : 200, HTML
s --> r : StatusPage or SourceError
r -> c : note_poll (values, reachability, error counters)
r -> db : insert_changed (changed values and keepalive)
@enduml
```

</details>

A failed read keeps the last page in memory for the pages, which mark it as old; the metrics drop the values. After the store, the round reads every optional source that is on, one after the other; a source that a write holds is left out of the round. The Modbus source reads every page of the register map, 23 requests with a pause of 50 ms between two, and never writes the notification register. A page the firmware refuses with a Modbus exception is left out and named, unless it holds a point (MEASURE, the first INSTALLER page, USER, and the timer blocks of the filtration, the light and AUX1 to AUX4); then the read fails. The recorder starts the next round one interval after the start of the last one; a change of the interval in the settings dialog applies at once.

### 6.2 OpenID Connect

As in meiertobler-ui: `/auth/login` redirects to the provider with state, nonce and PKCE; `/auth/callback` checks the state against the flow cookie, exchanges the code, verifies the ID token against the provider's keys and checks `OIDC_REQUIRED_GROUP` in the claim `groups`. The session cookie is `HttpOnly`, `SameSite=Strict` and bound to `BASE_PATH`. Without OpenID Connect, `/api/session` opens a session for every browser, so the changes of the settings carry a CSRF token. Every request of a session renews its idle timeout, except `/api/current?renew=false`: the header reads it on every page other than the overview, so an open page does not keep its session.

### 6.3 Write through an optional source

The browser checks the value against the bounds of its point and asks for confirmation. The service checks it again, holds the lock of the source, so no read round reads the source until the write is logged, reads the source for the value before, writes, and reads back: at once for Modbus, every 2 seconds for up to 30 seconds for the cloud, which applies a write after it accepted it. The outcome is `confirmed`, `differs` or `readback_failed`; the change log keeps it with the user, the old value, the value read back and, where it differs, the value sent.

A Modbus write uses function 0x10, then writes 1 to 0x02F0 (save to EEPROM) and 1 to 0x02F5 (apply), with pauses of 50 ms and 100 ms; a relay of the light or of AUX1 to AUX4 is set by its timer block (3 always on, 4 always off) and applied without saving. A filtration time rewrites its timer block of 15 registers, start and interval, so the other end stays. A cloud write sends the top-level branch of the pool document with the new value (`operation: "WRP"`); a path of four or more parts sends its second level only.

### 6.4 Settings dialog

A change passes the bounds of its field and the check across the session limits, enters `operating_settings` and the change log in one transaction, and applies at once: the read timeout to the source, the session limits to the sessions, the interval to the recorder.

## 7. Deployment View

![Deployment](deployment.svg)

<details>
<summary>PlantUML</summary>

```plantuml
@startuml deployment
node "Swarm stack home" {
  node "vistapool-ui" as ui
  database "postgres" as db
}
node "Traefik" as traefik
node "Authentik" as idp
node "Prometheus" as prometheus
node "VistaPool Wi-Fi module\n(vista-pool.home.arpa)" as module
node "RS485 gateway\n(vista-pool-modbus.home.arpa)" as gateway
cloud "Vistapool cloud" as vcloud
traefik --> ui : PathPrefix /vistapool, port 8080
ui --> db : POSTGRES_*
ui --> idp : OIDC, group Home
prometheus --> ui : port 8619, bearer token
ui --> module : GET /
ui --> gateway : Modbus TCP 502, optional
ui --> vcloud : HTTPS, optional
@enduml
```

</details>

The development stack of `npm start` runs the image with a MariaDB and publishes port 8080 on 127.0.0.1:8743. The test stack `tests/compose.yml` runs the fake controller, PostgreSQL, MariaDB, MySQL, Keycloak and eight variants of the service; the history test has a fake controller and a MariaDB database of its own, so no other test leaves values in the history it reads.

## 8. Cross-cutting Concepts

### 8.1 Errors

Every failure is an `ApiError` with a code, an English message and parameters; the frontend turns the code into the sentence of the user's language and shows the message as technical detail. A failed read of the status page has the codes `device_unreachable`, `device_timeout`, `device_status` and `device_unreadable`; the optional sources add `device_rejected` (a Modbus exception, a refused cloud command) and `device_unauthorized` (a refused cloud login). A failure of an optional source carries the code `source_…` of the same case, with the source as a parameter, so the message names the gateway or the cloud and not the controller.

### 8.2 Values without a number

The parser distinguishes «not available» (the page says so), «missing» (no row) and «unreadable» (a text, or another unit than the controller uses). All three store no number: the history stores `NULL`, so a gap shows in the chart, and the metric has no sample.

### 8.3 Translations

The four language files have the same keys and placeholders; tests check that every key the frontend uses, every key of ui-kit (`ui_kit::KEYS`) and every error code of the service has a text, and that no text contains ß. ui-kit asks the frontend for its texts through the function `state::translate`, which `ui_kit::text::install` receives with the four languages; ui-kit keeps the chosen language in the browser.

### 8.4 Base path

The service answers below `BASE_PATH`; the page carries it in its `<base>` element, the session cookie in its `Path`. The metrics listener ignores it.

### 8.5 Design

The page links `ui-kit.css` first, the stylesheet of ui-kit with its palette layer, role layer, light and dark theme and every shared component, then `style.css` with the rules of the pages of vistapool-ui. The page layout, the panel of a card and the card of a current value follow the page rules of meiertobler-ui, which ui-kit.css does not carry; the rest of `style.css` lays out the tables, the editors of the points, the settings and the head of the overview. A test reads the computed style of the shared elements with and without `style.css` and expects no difference.

## 9. Architecture Decisions

### 9.1 The sources of the values

The recorder uses the status page if its URL is configured, or by default if no gateway or cloud is configured. Each gateway or cloud configured through its own settings can provide measurements independently. The recorder keeps the status page's numbers where available and fills in missing measurements from Modbus, then the cloud.

| Source | Gain | Price | What the owner provides |
| --- | --- | --- | --- |
| Status page of the Wi-Fi module (always on) | No account, no gateway, no internet. | Five values only; no setpoints; the scaling of ORP is unconfirmed; the page format is undocumented and may change with the module's firmware. | Nothing. |
| Modbus RTU over an RS485-to-TCP gateway (optional) | The full register map of the controller: measurements (pH 0x0102 in hundredths, ORP 0x0103 in mV, chlorine 0x0104 in hundredths of ppm, conductivity 0x0105, temperature 0x0106 in tenths of °C, hydrolysis 0x0101 in tenths) and the setpoints (pH 0x0504 and 0x0505, ORP 0x0508, chlorine 0x050A, hydrolysis 0x0502), filtration, light and relays; local, no account. | Hardware on the RS485 bus; a second Modbus master can disturb the Wi-Fi module on the same bus; every write of a setting is saved to the EEPROM, which is rated for 100000 writes. | The gateway wired to the controller's bus, its address and port, and the Modbus unit id. |
| Vistapool cloud (optional) | The values the Vistapool app shows, and its writes, without hardware. | Needs internet and the cloud of the vendor; the account can change the controller, so the service holds a credential that can write; the interface is the vendor's undocumented app interface. | The e-mail address and password of the Vistapool account, as Docker secrets, and the module linked to that account. |

Sources: `python-neopool-modbus` (`registers.py`, `client.py`, `decoders.py`, `status_mask.py`), which the integration `svasek/homeassistant-vistapool-modbus` uses; `aioaquarite` (`auth.py`, `client.py`, `const.py`, `PROTOCOL.md`), which the Home Assistant integration `vistapool` uses; read on 2026-12-01.

### 9.2 Cloud documents through REST

`aioaquarite` keeps a Firestore live stream over gRPC. The service reads the user and pool documents with the Firestore REST interface at every read interval instead, so it needs no gRPC stack and fits the recorder's rounds. The controller rewrites its document about every 11 seconds, so a read interval of 60 seconds misses nothing the document holds. The real cloud was never contacted; the tests run against the fake of `crates/fake/src/cloud.rs`.

### 9.3 Sign-in without OpenID Connect

meiertobler-ui signs in with the login of its device. The pool controller has no login, so without OpenID Connect the interface needs none, and the sample binds its port to 127.0.0.1. The deployment uses OpenID Connect with the group `Home`.

### 9.4 Identity provider of the tests

The tests sign in at Keycloak (`quay.io/keycloak/keycloak:latest`). Authentik, which the deployment uses, publishes release tags and no `latest` tag, and the images of this project follow `latest`. Both speak the same OpenID Connect; the tests check the flow, the group claim and the logout.

### 9.5 One reader

Only the recorder task reads the controller. The pages and the metrics show its last result, so a dozen open browsers or a frequent scrape put no load on the Wi-Fi module.

### 9.6 Components from ui-kit

The frontend takes every component ui-kit offers instead of its own: the header, the levels, the board, the charts, the help, the popovers, the fields and the formats. `crates/frontend/Cargo.toml` names ui-kit by the repository of meiertobler-ui without a revision, as every dependency of the project follows its newest version; `Cargo.lock` records the commit a build uses. The image build reads the path of that commit from `cargo metadata` and copies its `ui-kit.css` beside the page, so the stylesheet and the components always come from the same commit. A case ui-kit does not cover goes to meiertobler-ui as a request, and the frontend uses the nearest component until then (`TODO.md`).

The level and the arrangement of the board stay in the browser (`userview.rs`, FEATURES.md A11): ui-kit stores them through the functions the frontend installs, here `localStorage` under the base path and the user. The state of the controller is read once for the whole interface (`status.rs`) and feeds the header, the cards and the device line of the overview.

## 10. Quality Requirements

| Scenario | Measure |
| --- | --- |
| The controller is switched off. | The overview names the cause within one interval plus the timeout; the metrics show `vistapool_device_reachable 0`. |
| The controller changes the page format. | A page without known rows is `device_unreadable`; a changed value text is «unlesbar»; nothing is stored as a wrong number. |
| A service request writes to the status page. | Never: the source sends `GET /` only, and a test checks every request the fake received. |
| A write goes through a source that is off. | Refused with `source_off`; nothing reaches the gateway or the cloud, which the tests check on the fakes. |

## 11. Risks and Technical Debt

### 11.1 Scaling of the redox potential

The status page shows ORP values around 7 mV (7.05 and 7.47 mV on 2026-12-01). Pool ORP readings in Tasmota's NeoPool documentation are whole millivolts (752 mV at a setpoint of 750 mV), and the register 0x0103 holds the raw value. The page therefore probably divides the register by 100. No source confirms it. The interface and the metric show the value as the page writes it; a comparison with the display of the controller or the Vistapool app decides the factor.

### 11.2 Undocumented page

The status page is no documented interface. The parser reads rows by their label and tolerates entities, decimal commas and missing rows; a firmware with other labels shows the values as missing.

### 11.3 Optional sources never measured

Neither the gateway nor the cloud existed at the time of writing; both sources were tested against fakes built from the library sources. The first start against the real gateway and the real account shows whether the register map, the unit id, the cloud paths and the write format hold. The redox setpoint (0x0508) is written in mV without a factor, as the library reads it; the light reads as on only while its relay mode is «always on».

### 11.4 Vendored dependency

`vendor/paste` replaces the unmaintained `paste` crate (SECURITY-WORKAROUNDS.md).

### 11.5 Gaps of ui-kit

ui-kit was built for meiertobler-ui. Where it lacks a case vistapool-ui needs, the frontend uses the nearest component, and `TODO.md` names each gap with the request to meiertobler-ui: the decimals of a chart line, an optional sign-out and the brand symbol of the header, a period chooser, a time-of-day field, a note visible on a chart card, the page rules vistapool-ui copies, and the parts of its view model and dependencies that only meiertobler-ui uses.

## 12. Glossary

| Term | Meaning |
| --- | --- |
| Status page | The HTML page «Pool status» the Wi-Fi module serves at `/`. |
| Wi-Fi module | The network module of the VistaPool controller, at `vista-pool.home.arpa`. |
| ORP | Oxidation-reduction potential, the redox potential, in mV. |
| Node UUID | The id of the Wi-Fi module the status page names. |
| Read | One GET of the status page by the recorder. |
| Keepalive | The longest time an unchanged value goes unstored. |
| Raw sample | One stored value of a series at the time of its read. |
| Aggregate | Minimum, average and maximum of a series over 15 minutes. |
| Settings dialog | The page «Einstellungen», whose values take precedence over the environment variables. |
| Source | The interface through which the recorder reads the status page (`LocalPage`). |
| Optional source | A `ControlSource` that reads and writes the controller: `modbus` or `cloud`. |
| Point | A value of the controller an optional source reads, and where it is no measurement writes: `ph_high`, `light`. |
| Gateway | The RS485-to-TCP converter on the controller's bus that speaks Modbus TCP. |
| Unit id | The Modbus address of the controller behind the gateway. |
| ui-kit | The component library and stylesheet of meiertobler-ui that the frontend uses. |
| Level | «Einsteiger», «Standard» or «Profi»: decides the cards of a new arrangement, the length of a help and the pages of the header. |
| Board | The cards of the overview, which the user adds, removes, edits and moves. |
| EEPROM save | The write of 1 to register 0x02F0, which keeps a changed setting over a power cut. |
| Pool document | The Firestore document `pools/<id>` of the cloud with every value of the pool. |
| Fake | The test controller of `crates/fake`. |
