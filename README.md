# vistapool-ui

See the water temperature, pH, redox potential, chlorine and conductivity of your pool, follow them over days and years, feed them to Prometheus, and set the setpoints, the filtration, the light and the auxiliary relays. vistapool-ui reads a Sugar Valley / Hayward VistaPool pool controller over its Wi-Fi module and records the values in PostgreSQL, MariaDB or MySQL.

vistapool-ui reads the configured sources at a fixed interval, stores every change, draws the history and exports the values as Prometheus metrics. It reads the local status page, Modbus TCP through an RS485 gateway, or the Vistapool cloud of the owner's account. Modbus and the cloud also support writes.

[Features](FEATURES.md) · [Tests](TESTS.md) · [Architecture](ARCHITECTURE.md) · [Changelog](CHANGELOG.md) · [Bugs](BUGS.md) · [Security workarounds](SECURITY-WORKAROUNDS.md)

## Usage

### Overview

Open the address supplied by the operator; in the sample installation this is `http://localhost:8743`. With OpenID Connect, «Anmelden» opens the identity provider first.

The header of every page names the pages, the state of the pool controller and the account; a click on the state shows the last read or its cause. The account menu holds the language, the level and the settings.

The overview shows whether the controller answers and when it was read last, then a card per value: water temperature, pH, redox potential (ORP), chlorine concentration and conductivity. A value the controller reports as «not available» shows «nicht verfügbar»; the controller delivers chlorine and conductivity only with their measuring modules. After a failed read the cards keep the last values, marked as old. The (i) button of a card explains the value.

Below the values, a card per value shows the history over 24 hours, 7 days, 30 days or 1 year. With a database, up to 2 days show every stored reading and longer periods 15-minute averages. Without a database the charts show the values read since the page opened. «Werte als Tabelle» in the menu of a card opens the values of its chart as a table.

The cards are arranged as in the Meier Tobler interface: «Kachel hinzufügen» (+) adds an own chart of several readings, one band per unit, or brings back a removed card; the menu of a card edits or removes it, and its handle moves it. The level in the account menu chooses the cards of a new arrangement: «Einsteiger» the water temperature, pH, redox potential and the history of the water temperature, «Standard» every value and its history, «Profi» the same and «Einstellungen» among the pages. The browser keeps the level and the arrangement.

The redox potential reads exactly as the status page of the controller writes it, with the unit mV. The page shows values around 7 mV; Tasmota reports whole millivolts for the same controller. Whether the page divides the value by 100 is open (ARCHITECTURE.md, chapter 11), so the interface shows the value unchanged.

### Control

«Steuerung» shows, for each optional source that is on, every value it reads: the measurements, the setpoints of pH (high and low), redox, chlorine and hydrolysis, the filtration mode, the manual filter pump, the start and end of the three filtration timers, the light and the auxiliary relays AUX1 to AUX4. A source that is off says which setting switches it on. Every value the source can write has a field and «Speichern»; the interface checks the value against its bounds, asks «… von … auf … setzen?», writes it, reads it back and names what the controller reports. Every write enters «Änderungen» with its user and its outcome. The cloud has no chlorine setpoint and no backwash; it applies a write within seconds, and the read-back waits up to 30 seconds for it.

### Errors and system

«Fehler» lists a failed read of the controller with its cause and every value without a number, each since when. «System» names the address of the controller, the node UUID of its Wi-Fi module, the version and the state of the recording. For each optional source it names its last read or the cause of its failure, whether it answers, its address and its failed reads; «Register» opens every register of the last Modbus read with its address and value.

### Settings and changes

«Einstellungen öffnen» on the system page opens the operating settings: read interval, keepalive, retentions, points per curve, read timeout and session limits. A stored value takes precedence over the environment variable and applies at once; «Umgebungsvariable verwenden» or «Vorgabe verwenden» removes it. Every field has a help button. «Änderungen» lists every change with its time, old and new value and user.

Choose Deutsch, Français, Italiano or English in the account menu of the header, or on the login page; the first visit uses the first offered browser language.

## Administration

### Login

The status page of the Wi-Fi module answers `GET /` with status 200 without any authentication: a single request on 2026-12-01 returned the page with no `WWW-Authenticate` header. Every device on the home network that reaches the module reads the pool values. The page itself shows values only and offers no form; `/api`, `/status` and `/json` answer 404, and the Modbus TCP port 502 refuses connections. Whether the module accepts writes on any other address was not tested, because this project sends the module no write. The Modbus port of the controller needs the RS485 gateway, and the Vistapool cloud needs the account of its owner.

When `OIDC_ISSUER_URL` is set, VistaPool opens the requested page with an active session. If the browser needs a session, VistaPool opens the identity provider directly and returns to the requested page after sign-in. The service admits members of `OIDC_REQUIRED_GROUP`. Without OpenID Connect it opens the requested page directly. The sample compose file binds the port to 127.0.0.1 for that configuration.

### Installation

```sh
docker pull mwaeckerlin/vistapool-ui
```

The image contains the service and the browser application; it runs without a shell as an unprivileged user and listens on port 8080 inside the container.

### Start the sample

```sh
npm start
```

The sample `docker-compose.yml` starts the interface with a MariaDB on `http://127.0.0.1:8743` and reads the controller at `http://vista-pool.home.arpa`. The database password is a Docker secret from the variable `VISTAPOOL_DB_PASSWORD`, which the shell that runs `npm start` sets. Set `VISTAPOOL_URL` to the address of your Wi-Fi module where that name does not resolve, for example `http://192.168.100.40`, and `VISTAPOOL_MODBUS_HOST` once the gateway is installed. `npm run stop` stops it.

### Optional sources

**Modbus TCP.** An RS485-to-Ethernet gateway on the EXTERNAL connector of the controller (pin 3 A+, pin 4 B−, pin 5 GND), set to 19200 8N1 and the mode «Modbus TCP ⇄ RTU» on port 502, gives the full register map of the controller. `VISTAPOOL_MODBUS_HOST` switches the source on, for example `vista-pool-modbus.home.arpa`; `VISTAPOOL_MODBUS_PORT` and `VISTAPOOL_MODBUS_UNIT_ID` follow the gateway (unit 1, some firmware uses 2). Every read round reads every page of the register map as `python-neopool-modbus` reads it (MEASURE, MODBUS, GLOBAL, FACTORY, INSTALLER with the twelve timer blocks, USER, MISC), 23 requests; it never writes the notification register. A page the controller refuses and that holds no value of «Steuerung» is left out of the round, and «Register» names it; a refused page with such a value fails the read. A write is followed by «save to EEPROM» and «apply», as the controller demands; the EEPROM is rated for 100000 writes.

**Vistapool cloud.** The account of the Vistapool app switches the source on: its e-mail address and password as two Docker secrets, `VISTAPOOL_CLOUD_EMAIL_FILE` and `VISTAPOOL_CLOUD_PASSWORD_FILE`. The login also needs `VISTAPOOL_CLOUD_API_KEY`, the web key of the Hayward cloud: the Vistapool web app at `https://hayward-europe.web.app/` sends it with every login, and the library `aioaquarite` carries it in its source. It is public and belongs to Hayward, so this repository does not contain it. The service signs in at Firebase as the app does, reads the pool document from Firestore and writes through the cloud function `sendPoolCommand`. Where the account holds several pools, `VISTAPOOL_CLOUD_POOL_ID` names one. The addresses of the cloud are settings with the addresses of the Hayward cloud as defaults; the tests point them at a fake. The service was built from the source of the library `aioaquarite`, which the Home Assistant integration «vistapool» uses, and never against the real cloud.

Without gateway or cloud settings the service runs with the status page alone. Set the cloud variables and omit `VISTAPOOL_URL` to use the cloud alone. The System page lists which measurements the configured sources supply.

### Configuration

Every setting is an environment variable with a default. A secret comes from a file, as Docker secrets provide it.

| Variable | Default | Meaning |
| --- | --- | --- |
| `VISTAPOOL_URL` | `http://vista-pool.home.arpa` if neither Modbus nor the cloud is configured | The address of the controller's Wi-Fi module, `http://` or `https://`. Omit it or set it to `off` when using Modbus or the cloud without a Wi-Fi module. |
| `VISTAPOOL_TIMEOUT` | `10s` | How long a read waits for the controller, the gateway or the cloud, from `1s` to `5m`. |
| `VISTAPOOL_MODBUS_HOST` | none | Host name or address of the Modbus TCP gateway; set, the Modbus source is on. |
| `VISTAPOOL_MODBUS_PORT` | `502` | Port of the gateway. |
| `VISTAPOOL_MODBUS_UNIT_ID` | `1` | Unit id of the controller behind the gateway, 0 to 247. |
| `VISTAPOOL_CLOUD_EMAIL_FILE` | none | A Docker secret with the e-mail address of the Vistapool account; with the password file, the cloud source is on. |
| `VISTAPOOL_CLOUD_PASSWORD_FILE` | none | A Docker secret with the password of the Vistapool account. |
| `VISTAPOOL_CLOUD_POOL_ID` | the first pool | The pool of the account the source reads and writes. |
| `VISTAPOOL_CLOUD_API_KEY` | none; required with the cloud source | The public web key of the Hayward cloud, which the login sends as the Vistapool web app does. |
| `VISTAPOOL_CLOUD_AUTH_URL` | `https://identitytoolkit.googleapis.com/v1/accounts` | The login service. |
| `VISTAPOOL_CLOUD_TOKEN_URL` | `https://securetoken.googleapis.com/v1/token` | The service that renews a login. |
| `VISTAPOOL_CLOUD_FIRESTORE_URL` | `https://firestore.googleapis.com/v1/projects/hayward-europe/databases/(default)/documents` | The documents of the users and pools. |
| `VISTAPOOL_CLOUD_FUNCTIONS_URL` | `https://europe-west1-hayward-europe.cloudfunctions.net` | The cloud functions that take a write. |
| `VISTAPOOL_CLOUD_REFERRER` | `https://hayward-europe.web.app/` | The origin the login names, as the web app does. |
| `RECORDER_INTERVAL` | `60s` | How often the service reads the controller, from `1s` to `1d`. |
| `RECORDER_KEEPALIVE` | `15m` | An unchanged value is stored again after this time, from `1m` to `1d`. |
| `RECORDER_RAW_RETENTION` | unlimited | How long the single stored readings stay; a set value is at least `1d`. |
| `RECORDER_AGGREGATE_RETENTION` | unlimited | How long the 15-minute averages stay; a set value is at least `1d`. |
| `CHANGES_RETENTION` | unlimited | How long the change log entries stay; a set value is at least `1d`. |
| `HISTORY_MAX_POINTS` | `1000` | Most points per curve in one history answer, from 10 to 100000. |
| `SESSION_IDLE_TIMEOUT` | unlimited | A session ends after this time without a request; the reads of the header on a page other than the overview do not count. A set value is at least `1s` as a variable and `1m` in the settings dialog. |
| `SESSION_MAX_AGE` | unlimited | A session ends after this time in any case; at least `1s` as a variable and `1m` in the settings dialog, and not shorter than the idle timeout. |
| `SETTINGS_DIALOG` | `true` | `false` hides the settings dialog; then only the variables apply. |
| `MYSQL_HOST` | none | Host, with `:port` where it differs, of a MariaDB or MySQL server; without it and without `POSTGRES_HOST` nothing is recorded. |
| `MYSQL_DATABASE` | `vistapool` | The database on that server. |
| `MYSQL_USER` | `vistapool` | Its user. |
| `MYSQL_PASSWORD` | none | Its password; use `MYSQL_PASSWORD_FILE` instead in production. |
| `MYSQL_PASSWORD_FILE` | none | A Docker secret with the password. |
| `POSTGRES_HOST` | none | Host, with `:port` where it differs, of a PostgreSQL server. Set `MYSQL_HOST` or `POSTGRES_HOST`, not both. |
| `POSTGRES_DB` | `vistapool` | The database on that server. |
| `POSTGRES_USER` | `vistapool` | Its user. |
| `POSTGRES_PASSWORD` | none | Its password; use `POSTGRES_PASSWORD_FILE` instead in production. |
| `POSTGRES_PASSWORD_FILE` | none | A Docker secret with the password. |
| `BASE_PATH` | `/` | The path prefix the service answers below, for example `/vistapool/`. |
| `PUBLIC_URL` | none | The origin the browser uses, like `https://swarm-01`, without a path; OpenID Connect needs it. |
| `SESSION_COOKIE_SECURE` | `true` | `false` lets the session cookie travel over plain HTTP. |
| `OIDC_ISSUER_URL` | none | The issuer of the identity provider; set, the interface signs in through OpenID Connect. |
| `OIDC_CLIENT_ID` | none | The client of this service at the provider. |
| `OIDC_CLIENT_SECRET_FILE` | none | A Docker secret with the client secret. |
| `OIDC_SCOPES` | `openid profile email` | The scopes the sign-in asks for. |
| `OIDC_REQUIRED_GROUP` | none | Only members of this group (claim `groups`) sign in. |
| `OIDC_ADMIN_GROUP` | none | Only members of this group change the settings; without it every signed-in user may. |
| `OIDC_JWKS_FILE` | none | The signing keys of the provider from a file instead of its `jwks_uri`. |
| `METRICS_PORT` | none | The port inside the container on which a second listener serves `GET /metrics`; the reserved value is `8619`. Empty serves no metrics. |
| `METRICS_TOKEN_FILE` | none | A Docker secret with a bearer token; set, `/metrics` answers 401 without `Authorization: Bearer <token>`. |

The operating settings `VISTAPOOL_TIMEOUT`, `RECORDER_INTERVAL`, `RECORDER_KEEPALIVE`, `RECORDER_RAW_RETENTION`, `RECORDER_AGGREGATE_RETENTION`, `CHANGES_RETENTION`, `HISTORY_MAX_POINTS`, `SESSION_IDLE_TIMEOUT` and `SESSION_MAX_AGE` can also be changed in the settings dialog while the service runs; a value of the dialog takes precedence over its variable. The settings of the optional sources take effect at the start.

### Metrics

With `METRICS_PORT=8619` the listener serves the Prometheus text format (`text/plain; version=0.0.4`) at `/metrics` of that port, outside `BASE_PATH`; every other path answers 404, and port 8080 serves no metrics. A scrape renders the state of the last read and sends no request to the controller, so the scrape interval should be the read interval (60s).

| Metric | Type | Meaning |
| --- | --- | --- |
| `vistapool_ui_build_info{version}` | gauge | 1, with the version of vistapool-ui. |
| `vistapool_device_reachable` | gauge | 1 when the controller answered the last read, 0 when it did not; absent before the first read. |
| `vistapool_last_successful_poll_timestamp_seconds` | gauge | Unix time of the last round in which a configured source answered successfully. |
| `vistapool_poll_errors_total{reason}` | counter | Rounds without a successful read since startup, by reason: `unreachable`, `timeout`, `http`, `parse`, `rejected`, `unauthorized`; each from 0. |
| `vistapool_recorder_last_write_timestamp_seconds` | gauge | Unix time of the last round the database accepted; absent without a database. |
| `vistapool_recorder_interval_seconds` | gauge | The read interval in effect. |
| `vistapool_water_temperature_celsius` | gauge | Water temperature. |
| `vistapool_ph` | gauge | pH value. |
| `vistapool_orp_millivolts` | gauge | Redox potential in millivolts as the source reports it. Scaling of the local status page is open. |
| `vistapool_chlorine_ppm` | gauge | Chlorine concentration. |
| `vistapool_conductivity_percent` | gauge | Conductivity. |
| `vistapool_reading_missing{reading}` | gauge | 1 when the page gave no number for `temperature`, `ph`, `orp`, `chlorine` or `conductivity`, else 0. |
| `vistapool_source_enabled{source}` | gauge | 1 when the optional source `modbus` or `cloud` is on, 0 when its settings are not set. |
| `vistapool_source_reachable{source}` | gauge | 1 when the source answered its last read, 0 when it did not; absent while it is off. |
| `vistapool_source_last_successful_poll_timestamp_seconds{source}` | gauge | Unix time of the last successful read of the source. |
| `vistapool_source_poll_errors_total{source,reason}` | counter | Failed reads of the source since the start: `unreachable`, `timeout`, `http`, `parse`, `rejected`, `unauthorized`; each from 0. |

A value without a number has no sample, and after a failed read the values and `vistapool_reading_missing` disappear, so Prometheus marks them stale instead of keeping an old value. `tests/fixtures/metrics-exposition.txt` is an exposition the browser tests capture from the test stack.

Prometheus with the token:

```yaml
scrape_configs:
  - job_name: vistapool-ui
    scrape_interval: 60s
    authorization:
      type: Bearer
      credentials_file: /run/secrets/vistapool_metrics_token
    static_configs:
      - targets: ["tasks.home_vistapool-ui:8619"]
```

### Recording

Every read gives one value per series. The service stores a value when it differs from the last stored one, a value that is no longer available included, and an unchanged value at least every `RECORDER_KEEPALIVE`; a stored value holds until the next one. Every hour the service aggregates the readings into 15-minute averages with minimum and maximum and applies the retentions. Every retention is unlimited by default.

### Deployment

The deployment runs the image `mwaeckerlin/vistapool-ui` in a stack beside a database, behind a reverse proxy with OpenID Connect:

```yaml
services:
  vistapool-ui:
    image: mwaeckerlin/vistapool-ui
    environment:
      VISTAPOOL_URL: http://vista-pool.home.arpa
      BASE_PATH: /vistapool/
      PUBLIC_URL: https://swarm-01
      OIDC_ISSUER_URL: https://swarm-01/auth/application/o/vistapool/
      OIDC_CLIENT_ID: vistapool
      OIDC_CLIENT_SECRET_FILE: /run/secrets/vistapool_oidc_secret
      OIDC_REQUIRED_GROUP: Home
      POSTGRES_HOST: postgres
      POSTGRES_PASSWORD_FILE: /run/secrets/vistapool_db_password
      METRICS_PORT: "8619"
      METRICS_TOKEN_FILE: /run/secrets/vistapool_metrics_token
      VISTAPOOL_MODBUS_HOST: vista-pool-modbus.home.arpa
      VISTAPOOL_CLOUD_EMAIL_FILE: /run/secrets/vistapool_cloud_email
      VISTAPOOL_CLOUD_PASSWORD_FILE: /run/secrets/vistapool_cloud_password
      VISTAPOOL_CLOUD_API_KEY: <the web key of the Hayward cloud>
    secrets: [vistapool_oidc_secret, vistapool_db_password, vistapool_metrics_token, vistapool_cloud_email, vistapool_cloud_password]
```

Use the lines for the sources installed or configured. For a cloud-only installation, omit `VISTAPOOL_URL` and the Modbus line, and provide the cloud account secrets and web key.

The identity provider registers the redirect address `<PUBLIC_URL><BASE_PATH>auth/callback`, for example `https://swarm-01/vistapool/auth/callback`, and puts the group names into the claim `groups`.

### Security trade-offs

- **No sign-in without OpenID Connect.** Without `OIDC_ISSUER_URL` every browser that reaches the port reads the values, changes the settings and, with an optional source on, writes the setpoints, the filtration, the light and the relays of the pool. Bind the port to 127.0.0.1 as the sample does, or set OpenID Connect; the start log warns.
- **Every signed-in user writes the pool.** With an optional source on, every member of `OIDC_REQUIRED_GROUP` can change the setpoints, the filtration, the light and the relays; `OIDC_ADMIN_GROUP` restricts the operating settings only. Every write enters «Änderungen» with its user. Keep `OIDC_REQUIRED_GROUP` to the people who may operate the pool.
- **A cloud account that can write.** The account in the cloud secrets can change the pool through the cloud; the service holds it in memory and never logs it.
- **Metrics without a token.** With `METRICS_PORT` set and no `METRICS_TOKEN_FILE`, every container that reaches the port reads the pool values. Put the service on a network that only Prometheus shares, or set the token; the start log warns.
- **Session cookie over HTTP.** `SESSION_COOKIE_SECURE=false` sends the session cookie over plain HTTP; use it only behind a proxy on the same host or in a test.
- **Unlimited sessions and retentions.** Sessions and data have no time limit by default; set the limits where the policy demands them.
- **An open overview keeps its session.** The overview reads the current values every read interval, at least every 2 seconds, so `SESSION_IDLE_TIMEOUT` does not end the session of an open overview. On the other pages the header reads only the state of the controller, and these reads do not count as activity. `SESSION_MAX_AGE` ends a session in any case.

### Stop, backup and logs

`npm run stop` stops the sample. The history lives in the database; back it up with the tools of the database server (`mariadb-dump`, `pg_dump`). `docker compose logs vistapool-ui` shows the start log, which names the address of the controller, whether the history is recorded, and every refused setting.

## Development

Prerequisites: Docker with BuildKit, Node.js with npm, and `npm run setup:browsers` for Chromium and Firefox.

| Command | Effect |
| --- | --- |
| `npm run lock` | Writes `Cargo.lock` from the manifests, in Docker. |
| `npm run build` | Builds the image of the sample. |
| `npm test` | Runs every test through `tests/run.mjs` (TESTS.md). |
| `npm run test:list` | Lists the tests with their state. |
| `npm run test:clean` | Removes a test stack an interrupted run left. |
| `npm run build:doc` | Renders the PlantUML diagrams of FEATURES.md and ARCHITECTURE.md. |

The Rust workspace has five crates: `readings` (the values, the parser of the status page and the points of the optional sources, shared by all), `i18n` (the four languages), `server` (the service), `fake` (the test controller: status page, Modbus gateway and cloud) and `frontend` (the Leptos application, compiled to WebAssembly). ARCHITECTURE.md describes the building blocks.

The frontend takes its components and its stylesheet from `ui-kit`, the library of [meiertobler-ui](https://github.com/mwaeckerlin/meiertobler-ui), as a git dependency without a fixed revision; `Cargo.lock` records the commit, and `npm run lock` moves it to the newest. The image build copies `ui-kit.css` from that same source, and `index.html` links it before `crates/frontend/static/style.css`, which holds only the rules of the pages of vistapool-ui. Every text of ui-kit (`ui.*`) stands in the four translation files of `crates/i18n`; a unit test checks them against the keys ui-kit lists. A component vistapool-ui needs and ui-kit lacks goes to meiertobler-ui as a request; `TODO.md` lists the open ones.

## Internals

The recorder uses the configured sources for current measurements and history. When several sources provide a measurement in the same round, the status page takes precedence, followed by Modbus and the cloud. The Modbus gateway and the cloud implement `ControlSource`. See ARCHITECTURE.md, chapter 9, for the source requirements. The redox setpoint of Modbus register 0x0508 is written in millivolts without a factor, as `python-neopool-modbus` reads it.

## License

vistapool-ui is free software under the GNU General Public License, version 3 or later ([LICENSE](LICENSE)).
