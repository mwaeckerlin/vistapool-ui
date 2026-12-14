# Features

Reader: users, operators and developers of vistapool-ui. The interface reads a Sugar Valley / Hayward VistaPool pool controller over its Wi-Fi module, shows its values and records them in PostgreSQL, MariaDB or MySQL. [TESTS.md](TESTS.md) lists the tests for each feature.

The interface has the style, the design and the mechanisms of meiertobler-ui: sign-in, base path, database, recorder, settings dialog, change log and languages. The header, the levels, the board of the overview, the charts, the help, the fields and the stylesheet are the components of ui-kit, the library of meiertobler-ui, so both interfaces look and work alike (F16 to F19). Its metrics feed Prometheus and a Grafana dashboard.

## User story

![User story](user-story.svg)

<details>
<summary>PlantUML</summary>

```plantuml
@startuml user-story
state "Anmeldung" as Login
Login : {{salt\n{\n  <b>VistaPool\n  Die Werte sind nur nach der Anmeldung sichtbar.\n  [Anmelden]\n  Sprache | ^Deutsch^\n}\n}}
state "Identitätsdienst" as Provider
Provider : {{salt\n{\n  Username | "home-user"\n  Password | "********"\n  [Sign In]\n}\n}}
state "Übersicht" as Overview
Overview : {{salt\n{\n  VistaPool | Übersicht | Steuerung | Änderungen | Fehler | System | [Poolsteuerung antwortet] | [ohne Anmeldung]\n  Übersicht | [+] | [24 Stunden] | [7 Tage] | [30 Tage] | [1 Jahr]\n  Poolsteuerung: Zuletzt gelesen am 01.12.2026 18:30\n  Wassertemperatur 28.2 °C | pH 7.00 | Redoxpotenzial 7.47 mV\n  Verlauf: eine Karte mit Diagramm pro Messwert\n}\n}}
state "Steuerung" as Control
Control : {{salt\n{\n  <b>Modbus\n  {# Datenpunkt | Wert | Ändern\n  pH-Sollwert oben | 7.50 | "7.4  " [Speichern]\n  Licht | Aus | [X] Ein [Speichern] }\n  <b>Vistapool-Cloud\n  Die Vistapool-Cloud ist ausgeschaltet.\n}\n}}
state "Bestätigung" as Confirm
Confirm : {{salt\n{\n  «pH-Sollwert oben» von 7.50 auf 7.40 setzen?\n  [Bestätigen] | [Abbrechen]\n}\n}}
state "Fehler" as Errors
Errors : {{salt\n{\n  {# Betroffen | Ursache | Seit\n  Chlorkonzentration | nicht verfügbar | 01.12.2026 18:00 }\n}\n}}
state "System" as System
System : {{salt\n{\n  Adresse http://vista-pool.home.arpa\n  Node UUID 004000344D46500320383432\n  Aufzeichnung: Die Messungen werden gespeichert.\n  [Einstellungen öffnen]\n}\n}}
state "Einstellungen" as Settings
Settings : {{salt\n{\n  Messintervall | "60s  " | aus der Umgebungsvariable\n  [Speichern] | [Umgebungsvariable verwenden]\n}\n}}
state "Änderungen" as Changes
Changes : {{salt\n{\n  Einstellung ^Alle Einstellungen^\n  {# Zeit | Einstellung | Änderung | Benutzer\n  01.12.2026 18:40 | Messintervall | 60s → 30s | home-user }\n}\n}}
[*] --> Overview : without OpenID Connect
[*] --> Login : with OpenID Connect
Login --> Provider : Anmelden
Provider --> Overview : signed in, member of the group
Provider --> Login : refused, wrong group, foreign state
Overview --> Control : Steuerung
Control --> Confirm : Speichern with a valid value
Control --> Control : invalid value (message, nothing sent)
Confirm --> Control : Bestätigen (written, read back) / Abbrechen
Overview --> Errors : Fehler
Overview --> System : System
System --> Settings : Einstellungen öffnen
Settings --> Settings : Speichern / Umgebungsvariable verwenden
Settings --> Changes : Änderungen der Einstellungen
Overview --> Changes : Änderungen
Overview --> Login : Abmelden, session expired
@enduml
```

</details>

## Features

### F1 Read the pool controller

The service reads the status page of the controller's Wi-Fi module, which answers at its root address without a login, and takes from it the water temperature, the pH value, the redox potential (ORP), the chlorine concentration and the conductivity, and the node UUID of the module.

- Edge cases: a value the page reports as «not available» is not available; a row the page lacks is missing; a cell with a text or with another unit than the one the controller uses (°C, mV, ppm, %) is unreadable. Character references of the page (`&#176;`, `&deg;`, `&nbsp;`) read as their characters, and a decimal comma reads as a decimal point.
- Error cases: no connection, no answer within the read timeout, an answer with a status other than 200, and a page without any known row are failed reads with their cause (F5).
- The service only reads the status page: one GET of the root address per read, never another request. The browser never talks to the controller.
- The page shows the redox potential with the unit mV; the interface shows it unchanged. Whether the page divides the value by 100 is open (ARCHITECTURE.md, chapter 11).

### F2 Overview of the current values

The overview shows whether the controller answers and when it was read last, and a card per value with its name, its symbol, its value and unit, a state marker at the symbol and a help button (F11).

- The cards follow the reads: the interface asks the service for the last read once per read interval, at least every 2 seconds, on every page (F17).
- A value not available, missing or unreadable shows «nicht verfügbar», «fehlt» or «unlesbar» with a note; its marker is a warning, for unreadable an error.
- After a failed read the cards keep the last values, marked as old, and the state line names the cause and since when it fails.
- Before the first read the cards say «wird gelesen …».

### F3 History per value

Below the cards of the values, a card per value shows its course over 24 hours, 7 days, 30 days or 1 year; the buttons in the head of the page choose the period, the chosen one is pressed.

- With a database the charts come from the recorded history: up to 2 days every stored reading, longer periods as averages over 15 minutes with minimum and maximum. The line in the head of the page names which.
- Without a database the charts show the values read since the page opened, and there are no period buttons.
- Each chart has a crosshair with the value at the pointer; «Werte als Tabelle» in the menu of its card shows its values as a table. A value without points shows «Für diesen Zeitraum gibt es keine Werte.» The card of a chart with the redox potential notes above the chart that its scaling is not confirmed.
- A chart of readings with different units draws a band per unit, one above the other, on a shared time axis.

### F4 Recording

With a database the service stores the values of every read that changed, and an unchanged value at least every `RECORDER_KEEPALIVE`; a value that is no longer available is a change. Every hour it aggregates the readings into 15-minute averages and applies the retentions. Every retention is unlimited unless the operator sets one.

- Databases: PostgreSQL (`POSTGRES_*`), MariaDB or MySQL (`MYSQL_*`). Without one nothing is recorded, and the overview, the system page and the change log say so.
- A database failure stops nothing: the reads go on, the system page names the failure.

### F5 Errors

The page «Fehler» lists a failed read of the controller with its cause, and every value the last page gave no number for, each with the time since when it has been so. With every value there it says «Die letzte Messung hat jeden Wert geliefert.»; before the first read «Der Dienst hat die Poolsteuerung noch nicht gelesen.»

### F6 Settings dialog

The operator changes the operating settings while the service runs: read interval, keepalive, the three retentions, points per curve, read timeout, idle and maximum session duration. Each field shows its value, its source (dialog, environment variable, default) and its help; «Speichern» stores it and applies it at once, «Umgebungsvariable verwenden» or «Vorgabe verwenden» removes the stored value.

- A value outside its bounds is refused with its reason, and nothing changes.
- The dialog needs a database; with `SETTINGS_DIALOG=false` or without a database only the variables apply and the page says why.
- With OpenID Connect and `OIDC_ADMIN_GROUP`, only members of that group change the settings; the others see the values read-only.

### F7 Change log

The page «Änderungen» lists every change of a setting, newest first, with time, setting, old and new value and the user; a change without sign-in names «ohne Anmeldung». A filter offers the settings the log holds; the list pages by 50.

### F8 Prometheus metrics

With `METRICS_PORT` set, a second listener serves `/metrics` in the Prometheus text format, outside `BASE_PATH`, with an optional bearer token from `METRICS_TOKEN_FILE`. The metrics show the state of the last read and send no request to the controller. Each optional source (F14, F15) has its metrics too: on or off, reachable, last successful read, failed reads by reason. The README lists the metrics.

### F9 Sign-in

With `OIDC_ISSUER_URL` set, the interface signs in through OpenID Connect (authorization code flow with PKCE) and admits only members of `OIDC_REQUIRED_GROUP`; logout ends the session at the provider too. Without OpenID Connect the interface needs no sign-in, as the controller itself needs none (README, «Login»). Sessions have no time limit unless the operator sets one; an expired session shows the reason.

### F10 Languages

The interface speaks German (Swiss spelling, the default), French, Italian and English. The first visit takes the first offered browser language; the selector in the account menu of the header, and on the login page, changes it and the browser remembers the choice.

### F11 Help texts

Every value of the overview and every setting has a help button that explains it, its format, bounds and default; a help may link the page it names.

### F12 System page

The page «System» names the address of the controller, the source, the node UUID, the version, the state of the recording, each optional source with its state (last read, or the cause of its failure naming the source), whether it answers («Erreichbar»: Ja, Nein, unbekannt before the first read), its address and its failed reads, and leads to the settings. For the Modbus source, «Register» opens every register of its last read, input and holding registers, each with its address and value.

### F13 Deployment

One image `mwaeckerlin/vistapool-ui` without shell, run as an unprivileged user; the interface answers on port 8080 inside the container, below an optional `BASE_PATH`; the sample `docker-compose.yml` publishes it on 127.0.0.1:8743 with a MariaDB.

### F14 Modbus source, optional

With `VISTAPOOL_MODBUS_HOST` set, the service reads the controller over Modbus TCP through an RS485 gateway on its bus (port `VISTAPOOL_MODBUS_PORT`, default 502, unit `VISTAPOOL_MODBUS_UNIT_ID`, default 1) at every read interval, and the page «Steuerung» shows its points: water temperature, pH, redox potential, chlorine, conductivity, hydrolysis production; the setpoints pH high and low, redox, chlorine and hydrolysis; the filtration mode (manual, automatic, heating, smart, intelligent, backwash), the manual filter pump, the start and end of the filtration timers 1 to 3; the light; the relays AUX1 to AUX4.

- Every read reads every page of the register map, and the system page lists every register (F12). A page the controller refuses that holds no point of «Steuerung» is left out and named on the system page; a refused page with a point fails the read.
- A measurement of a module the controller does not detect reads «nicht verfügbar».
- Every point but the measurements can be written. «Speichern» checks the value against its bounds (pH 0 to 14, redox 0 to 1000 mV, chlorine 0 to 10 ppm, hydrolysis 0 to 100 g/h, a time of day, a known mode), asks for confirmation, writes, saves to EEPROM and applies, reads back and names what the controller reports: confirmed, another value, or a failed read-back. The change log names the write with its user, old and new value and outcome.
- Error cases: the gateway does not answer, does not answer in time, or answers with a Modbus exception; the page names the cause with the source and the exception, the metrics count it. A gateway address with a port or a scheme stops the start with a message that names the variable.
- Off, the page and the system page say which setting switches it on, and every write through it is refused.

### F15 Cloud source, optional

With `VISTAPOOL_CLOUD_EMAIL_FILE` and `VISTAPOOL_CLOUD_PASSWORD_FILE` set as Docker secrets and the web key of the Hayward cloud in `VISTAPOOL_CLOUD_API_KEY`, the service signs in to the Vistapool cloud with the owner's account, reads the pool document at every read interval and shows the same points as F14 on the page «Steuerung», except the chlorine setpoint, which the cloud does not carry.

- Writes as in F14, through the cloud; the cloud applies a write within seconds, so the read-back waits up to 30 seconds for the written value. Backwash cannot be set through the cloud; a pool the cloud reports offline takes no write.
- Error cases: the cloud files without `VISTAPOOL_CLOUD_API_KEY`, which stops the start with a message naming the variable; a refused login, an expired token (renewed five minutes before it expires, signed in anew where the renewal fails), a cloud that does not answer, a pool the account does not hold.
- Off, as in F14.

### F16 Configurable overview

The user arranges the cards of the overview as in meiertobler-ui: «Kachel hinzufügen» (+) in the head of the page adds an own chart of the chosen readings or brings back a card that was removed; the menu of a card shows its values as a table («Werte als Tabelle»), edits its readings and its display (current values or course, «Bearbeiten») and removes it («Entfernen»); its name is renamed in place, and its handle moves it.

- The cards stand in two rows: the current values, then the courses. An own chart of readings with different units draws a band per unit (F3).
- The level decides which cards a new arrangement shows (F18); the arrangement stays in the browser for this interface and this user (A11), and «Standard wiederherstellen» in the add dialog returns to the cards of the level.
- Edge cases: a removed card is offered again in the add dialog under «Messwerte und Vorlagen»; an own chart without a selected reading cannot be added.

### F17 Header with the state of the controller

Every page has the header of meiertobler-ui: the name «VistaPool», the pages «Übersicht», «Steuerung», «Änderungen», «Fehler» and «System», the state of the pool controller and the account menu.

- The state reads «Poolsteuerung antwortet», «Poolsteuerung antwortet nicht» or «Zustand unbekannt» with its marker; a click opens the state of the last read with its time or its cause, and the links to «Fehler» and «System».
- The state follows the reads on every page (F2). On a page other than the overview these reads leave the idle timeout of the session running, and a session that expired shows its reason with the next read (F9, A12).
- The account menu names the user, or «ohne Anmeldung», and holds the language (F10), the level (F18), the link to the settings and «Abmelden». Without OpenID Connect it offers no sign-out (A13).
- In a narrow window the pages move into the menu «Menü».

### F18 Levels

The account menu offers the levels «Einsteiger», «Standard» and «Profi»; a new browser starts at «Standard».

- «Einsteiger» shows the water temperature, the pH, the redox potential and the course of the water temperature; a help shows its first paragraph and «Mehr dazu».
- «Standard» shows every value and the course of every value.
- «Profi» shows what «Standard» shows and adds «Einstellungen» to the pages of the header.
- The level stays in the browser with the arrangement (A11); the account button names a level other than «Standard» beside the user.

### F19 Shared design

The interface uses the stylesheet and the components of ui-kit, the library of meiertobler-ui: the colours, fonts, spacing, header, cards, charts, help, popovers, fields and buttons are those of meiertobler-ui. The stylesheet of the interface adds only what ui-kit does not carry: the layout of the pages, the panel of a card and the card of a current value, which follow the page rules of meiertobler-ui, and the tables and fields of the pages of vistapool-ui.

## Assumptions

- **(A1)** Without OpenID Connect the interface needs no sign-in: meiertobler-ui signs in with the login of its device, and the pool controller has none. The deployment sets OpenID Connect.
- **(A2)** The database variables are those that meiertobler-ui's `settings.rs` reads: `MYSQL_*` and `POSTGRES_*`. meiertobler-ui reads no `MARIADB_*` variable and no SQLite.
- **(A3)** The metric of the conductivity is `vistapool_conductivity_percent`, the unit of Tasmota's NeoPool documentation; the measured page shows no conductivity value.
- **(A4)** The status page states no target range for pH or ORP, so the overview shows none. The setpoints stand on the page «Steuerung» where an optional source is on.
- **(A5)** The register map, the write procedure and the scalings of F14 follow the source of `python-neopool-modbus`, which the integration `homeassistant-vistapool-modbus` uses. The redox setpoint (0x0508) is written in mV without a factor. The light reads as on while its relay is switched on for good (relay mode 3); a light on its timer reads as off.
- **(A6)** The login, the documents and the write format of F15 follow the source of `aioaquarite`, which the Home Assistant integration «vistapool» uses. The service reads the documents with the Firestore REST interface instead of the library's live stream, and was tested against a fake only.
- **(A7)** Any session may write a point, as any session of meiertobler-ui may write a datapoint; `OIDC_ADMIN_GROUP` governs the settings dialog only.
- **(A8)** The address, port and unit id of the gateway are environment variables with defaults, like the address of the status page, and take effect at the start; the settings dialog holds the operating settings only.
- **(A9)** «Every register» is every page of the register map that `python-neopool-modbus` reads in a full read, the timer blocks included. The service reads them at every read interval and never writes the notification register, which that library clears after a read.
- **(A10)** A session limit set as an environment variable may be as short as one second, so a session can expire within seconds; meiertobler-ui demands a minute there. The settings dialog keeps the minute, so no click locks the users out.
- **(A11)** The level and the arrangement of the overview stay in the browser, per base path and user. meiertobler-ui keeps them in its service; the service of vistapool-ui keeps no view, and its users are few.
- **(A12)** The header reads the state of the controller on every page, as in meiertobler-ui. Only the reads of the overview count as activity of the session, because the overview shows the values; on every other page the idle timeout counts the requests of the page itself.
- **(A13)** Without OpenID Connect the service opens a session for every browser, so the account menu shows no «Abmelden»: a sign-out would open the next session at once.
- **(A14)** The cards of «Einsteiger» are the three values the controller always measures and the course of the water temperature; chlorine and conductivity need modules not every pool has.
