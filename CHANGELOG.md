- 2026-12-20 **0.1.23**
    - Use the same concise label as SmartGuard for 15-minute averages.
    - Use the current shared stylesheet and inline value editor.

- 2026-12-20 **0.1.22**
    - Preserve the marked drop position when the shared dashboard reflows during a drag.

- 2026-12-20 **0.1.21**
    - Use shared session startup and dashboard period navigation from lib-rust.

- 2026-12-19 **0.1.20**
    - Use the same navigation, components, styles, settings and recorder as the other MRW applications.
    - Build change-log rows from owned data and check the documentation and sign-in translations against the resolved server crate.
    - Keep the optional-source error tests when delegating HTTP responses to the shared server crate.

- 2026-12-17 **0.1.19**
    - Use the shared layout that keeps navigation visible while content scrolls.

- 2026-12-17 **0.1.18**
    - Fit notices to their text using the shared message layout.

- 2026-12-16 **0.1.17**
    - Validate live charts against recorded values in both browsers and check that an existing SSO session restores the original page.

- 2026-12-16 **0.1.16**
    - Load the translated startup texts from the VistaPool server.

- 2026-12-16 **0.1.15**
    - Use the corrected shared confirmation dialog.

- 2026-12-16 **0.1.14**
    - Use SmartGuard’s startup screen, device panels, editors and chart interactions.

- 2026-12-16 **0.1.13**
    - Check the shared error and source views in both browsers and include Keycloak startup diagnostics.

- 2026-12-16 **0.1.12**
    - Keep the source identifier available to both the control panel and its table.

- 2026-12-16 **0.1.11**
    - Use the corrected shared WebSocket URL handling.

- 2026-12-16 **0.1.10**
    - Use the shared WebSocket transport and settings. Hide unavailable controls and simplify the system and error views.

- 2026-12-16 **0.1.9**
    - Use more of the transparent MRW icon for the pool waves.

- 2026-12-16 **0.1.8**
    - Use signed day offsets in the VistaPool date selector.

- 2026-12-16 **0.1.7**
    - Use the shared filter build with its corrected label and field references.

- 2026-12-16 **0.1.6**
    - Share the SmartGuard page styling, dashboard controls, measurement cards, chart options and account menu.
    - Show minimum and maximum for the selected period and open OpenID Connect directly.
    - Enlarge the pool waves in the transparent MRW icon.

- 2026-12-15 **0.1.5**
    - Apply the VistaPool logo to the shared header through the brand stylesheet.

- 2026-12-15 **0.1.4**
    - Align redox charts with the other charts in the overview.
    - Use the 3D MRW pool logo in the header and browser tab.

- 2026-12-15 **0.1.3**
    - Open the identity provider directly when a new session is needed, and return to the requested page.
    - Use Modbus or cloud measurements in the overview and history without a Wi-Fi module.
    - Show available measurements and charts. List measurement availability under System.
- 2026-12-14 **0.1.2**
    - the cloud source needs `VISTAPOOL_CLOUD_API_KEY`, the public web key of the Hayward cloud; the repository no longer contains it, and a cloud without the key stops the start with a message that names the variable
- 2026-12-12 **0.1.1**
    - the image is published: the test of the shared design compares the header in Chromium on a layer of its own, as the edges of its text otherwise depend on the page layout
- 2026-12-11 **0.1.0**
    - the interface has the design and the components of the Meier Tobler interface: its header, cards, charts, help, menus and fields
    - the header shows on every page whether the pool controller answers, with the last read or its cause
    - the overview shows the water temperature, pH, redox potential, chlorine concentration and conductivity of the VistaPool controller, read from the status page of its Wi-Fi module, with the state of the last read
    - a chart per value shows the history over 24 hours, 7 days, 30 days or 1 year; without a database the values read since the page opened
    - the cards of the overview can be removed, brought back, edited, moved and renamed; an own chart shows several values, one band per unit; the browser keeps the arrangement
    - the levels «Einsteiger», «Standard» and «Profi» choose the cards, the length of the help and whether the settings stand among the pages
    - the recorder stores every changed value and an unchanged one at least every keepalive, in PostgreSQL, MariaDB or MySQL; every retention is unlimited by default
    - values reported as «not available», missing rows and unreadable cells are named and stored as gaps
    - «Fehler» names a failed read with its cause and every value without a number; «System» names the controller, its node UUID and the recording
    - the settings dialog changes the read interval, keepalive, retentions, points per curve, read timeout and session limits, each with its help; the change log names every change with its user
    - Prometheus metrics on a listener of their own, with an optional bearer token
    - «Steuerung» reads and writes the controller through two optional sources, Modbus TCP over an RS485 gateway and the Vistapool cloud: setpoints, filtration mode and times, light and AUX relays; every write asks for confirmation, is read back and enters the change log; a write through a source that is off is refused
    - each optional source names its state, whether it answers, its last read and its failed reads on the system page and in the metrics; a failure names the source and its cause
    - the Modbus source reads every page of the controller's register map, and the system page lists every register with its address and value
    - sign-in through OpenID Connect with a required group; without it the interface needs no sign-in
    - German, French, Italian and English
    - licensed under the GPL, version 3 or later
