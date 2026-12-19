import { test, expect, type Page } from '@playwright/test'
import { base, card, chart, openAccount, openMenu, overview, reset, tile } from './stack'

test.beforeEach(async () => { await reset() })

/** The keys of the cards the board shows, in their order. */
const shownCards = async (page: Page): Promise<string[]> =>
  page.locator('.board .dashboard-card').evaluateAll((cards) => cards.map((c) => c.getAttribute('data-card') ?? ''))

/** Chooses a level in the account menu of the header. */
async function chooseLevel (page: Page, level: 'beginner' | 'standard' | 'expert'): Promise<void> {
  await (await openAccount(page)).locator(`label[data-level="${level}"]`).click()
  await expect(page.locator(`#level-menu-${level}`)).toBeChecked()
  await page.keyboard.press('Escape')
}

test('F17 the header names the pages, the state of the pool controller and the account', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 })
  await overview(page, 'mariadb')
  const header = page.locator('header.top')
  await expect(header.locator('.brand .name')).toHaveText('VistaPool')
  const mark = header.locator('.brand .mark')
  const logo = mark.locator('img')
  await expect(logo).toBeVisible()
  await expect(mark).toHaveCSS('background-image', 'none')
  await expect(mark).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)')
  const favicon = page.locator('link[rel="icon"]')
  await expect(favicon).toHaveAttribute('type', 'image/png')
  const logoUrl = new URL('mrw-pool.png', page.url()).href
  await expect(logo).toHaveJSProperty('src', logoUrl)
  await expect(favicon).toHaveJSProperty('href', logoUrl)
  await expect.poll(() => logo.evaluate(image => (image as HTMLImageElement).naturalWidth)).toBeGreaterThan(0)
  const nav = page.getByRole('navigation', { name: 'Seiten' })
  for (const [width, layout] of [[1280, 'wide'], [500, 'compact']] as const) {
    await page.setViewportSize({ width, height: 900 })
    await expect(header).toHaveAttribute('data-layout', layout)
    await expect(header.locator('.account-button')).toHaveAccessibleName(/ohne Anmeldung/)
    await openMenu(page)
    await expect(nav.getByRole('link')).toHaveCount(2)
    for (const name of ['Übersicht', 'Steuerung']) {
      const entry = nav.getByRole('link', { name, exact: true })
      await expect(entry).toBeVisible()
      await expect(entry.locator('svg.icon')).toBeVisible()
    }
    await expect(nav.getByRole('link', { name: 'Übersicht', exact: true })).toHaveAttribute('aria-current', 'page')
  }
  await page.setViewportSize({ width: 1280, height: 900 })
  await expect(header).toHaveAttribute('data-layout', 'wide')
  // the state of the last read stands in the header on every page
  const status = header.locator('button.status')
  await expect(status).toHaveAttribute('data-state', 'ok')
  await expect(status).toHaveAttribute('title', 'Keine Störung')
  await expect(status.locator('.text')).toHaveText('Keine Störung')
  await status.click()
  const panel = page.locator('.status-panel')
  await expect(panel.locator('h2')).toHaveText('Poolsteuerung')
  await expect(panel.locator('.dot[data-state="ok"]')).toContainText('Zuletzt gelesen am')
  await expect(panel.getByRole('link', { name: 'Fehler', exact: true }).locator('svg.icon')).toBeVisible()
  await expect(panel.getByRole('link', { name: 'Einstellungen', exact: true })).toHaveCount(0)
  await panel.getByRole('link', { name: 'System' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'System' })).toBeVisible()
  await expect(status).toHaveAttribute('data-state', 'ok')
  // without OpenID Connect there is nobody to sign out: the account menu offers no sign-out
  const account = await openAccount(page)
  await expect(account.locator('.account-name')).toContainText('ohne Anmeldung')
  for (const name of ['Änderungen', 'Fehler', 'System', 'Einstellungen']) {
    const entry = account.getByRole('link', { name, exact: true })
    await expect(entry).toBeVisible()
    await expect(entry.locator('svg.icon')).toBeVisible()
  }
  await expect(account.getByRole('button', { name: 'Abmelden' })).toBeHidden()
})

test('F17 profile destinations stay accessible without a control source', async ({ page }) => {
  await overview(page, 'live')
  const destinations = [
    ['Änderungen', 'changes'],
    ['Fehler', 'errors'],
    ['System', 'system'],
    ['Einstellungen', 'settings']
  ]
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 800 })
    await expect(page.locator('header.top')).toHaveAttribute('data-layout', width === 390 ? /^(compact|tight)$/ : 'wide')
    await openMenu(page)
    const nav = page.getByRole('navigation', { name: 'Seiten' })
    await expect(nav.getByRole('link', { name: 'Übersicht', exact: true })).toBeVisible()
    await expect(nav.getByRole('link', { name: 'Steuerung', exact: true })).toHaveCount(0)
    await page.keyboard.press('Escape')
    for (const [name, path] of destinations) {
      const entry = (await openAccount(page)).getByRole('link', { name, exact: true })
      await expect(entry.locator('svg.icon')).toBeVisible()
      await entry.click()
      await expect(page).toHaveURL(`${base('live')}/${path}`)
      await expect(page.getByRole('heading', { name, level: 1, exact: true })).toBeVisible()
    }
  }
})

test('F17 a controller that does not answer turns the state in the header to an error', async ({ page }) => {
  await page.goto(base('down'))
  const status = page.locator('header.top button.status')
  await expect(status).toHaveAttribute('data-state', 'error')
  await expect(status).toHaveAttribute('title', 'Poolsteuerung antwortet nicht')
  await status.click()
  await expect(page.locator('.status-panel .dot[data-state="error"]')).toContainText('Die Poolsteuerung antwortet nicht')
})

test('F18 the level sets the cards of the overview, the help and the settings in the menu', async ({ page }) => {
  await overview(page, 'mariadb')
  // «Standard» is the level of a new browser: every available value and its chart.
  const standard = ['temperature', 'ph', 'orp', 'conductivity', 'chart:temperature', 'chart:ph', 'chart:orp', 'chart:conductivity']
  await expect.poll(async () => (await shownCards(page)).sort()).toEqual([...standard].sort())
  await openMenu(page)
  await expect(page.getByRole('navigation', { name: 'Seiten' }).getByRole('link', { name: 'Einstellungen' })).toHaveCount(0)
  await chooseLevel(page, 'beginner')
  await expect.poll(async () => (await shownCards(page)).sort()).toEqual(['chart:temperature', 'orp', 'ph', 'temperature'])
  // a beginner reads the first paragraph of a help and opens the rest on request
  await tile(page, 'orp').getByRole('button', { name: 'Hilfe zu Redoxpotenzial (ORP)' }).click()
  const help = page.locator('.popover:not([hidden])')
  await expect(help.locator('.help-text p[data-help-continued]')).toHaveCount(0)
  await help.getByRole('button', { name: 'Mehr dazu' }).click()
  await expect(help.locator('.help-text')).toContainText('Offen ist die Skalierung')
  await page.keyboard.press('Escape')
  await chooseLevel(page, 'expert')
  await (await openAccount(page)).getByRole('link', { name: 'Einstellungen' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Einstellungen' })).toBeVisible()
  // the level stays in this browser
  await page.reload()
  await expect(page.locator('header.top .account-button .label')).toContainText('Profi')
})

test('F16 a card is removed, an own chart is added and a removed card comes back, and the board stays so', async ({ page }) => {
  await overview(page, 'mariadb')
  await card(page, 'chart:orp').locator('button.chart-menu-button').click()
  await card(page, 'chart:orp').locator('[data-board-action="remove"]').click()
  await expect(card(page, 'chart:orp')).toHaveCount(0)
  // an own chart of the water temperature and the pH: one band per unit
  await page.locator('button.chart-add').click()
  const editor = page.locator('dialog.chart-editor')
  await expect(editor).toBeVisible()
  const search = editor.locator('input[type="search"]')
  for (const [term, key] of [['Wassertemperatur', 'temperature'], ['pH', 'ph']]) {
    await search.fill(term)
    await editor.locator(`label[data-option] input[value="${key}"]`).check()
  }
  await expect(editor.locator('[data-chosen-series]')).toHaveCount(2)
  await editor.getByRole('button', { name: 'Grafik hinzufügen' }).click()
  const own = card(page, 'custom:1')
  await expect(own).toBeVisible()
  await expect(own.locator('figure.chart path.series')).toHaveCount(2)
  await own.locator('button.chart-menu-button').click()
  await own.locator('[data-board-action="configure"]').click()
  await editor.getByRole('radio', { name: '1. Datenreihe', exact: true }).check()
  await page.keyboard.press('Escape')
  const comparison = own.locator('svg.scatter-plot')
  await expect(comparison.locator('.axis-label').last()).toContainText('Wassertemperatur')
  await expect(comparison.locator('circle[data-series="ph"]').first()).toBeVisible()
  // the removed chart comes back from the list of the existing cards
  await page.locator('button.chart-add').click()
  await editor.getByRole('button', { name: 'Messwerte und Vorlagen' }).click()
  await editor.locator('select').first().selectOption('chart:orp')
  await editor.getByRole('button', { name: 'Hinzufügen', exact: true }).click()
  await expect(card(page, 'chart:orp')).toHaveCount(1)
  const temperature = card(page, 'temperature')
  await temperature.locator('button.chart-menu-button').click()
  await temperature.locator('[data-board-action="configure"]').click()
  await editor.getByRole('checkbox', { name: 'Summe berechnen', exact: true }).check()
  await expect(temperature.locator('[data-card-sum="footer"] dd')).toHaveText('28.2 °C')
  await editor.getByRole('checkbox', { name: 'Summe', exact: true }).check()
  await page.keyboard.press('Escape')
  const featuredSum = temperature.locator('[data-card-sum="large"] .value')
  await expect(featuredSum).toHaveText('28.2 °C')
  // the board stays as the user left it in this browser
  await page.reload()
  await expect(comparison.locator('circle[data-series="ph"]').first()).toBeVisible()
  await expect(featuredSum).toHaveText('28.2 °C')
  await expect(card(page, 'chart:orp')).toHaveCount(1)
})

test('F3 F16 a chart of a card shows its readings and its values as a table', async ({ page }) => {
  await overview(page, 'mariadb')
  await expect(chart(page, 'temperature')).toBeVisible()
  await expect(chart(page, 'temperature')).toHaveAttribute('data-chart', /.+/)
  await card(page, 'chart:temperature').locator('button.chart-menu-button').click()
  const options = card(page, 'chart:temperature').locator('.chart-options')
  await expect(options.locator('[data-board-action="configure"]')).toBeVisible()
  await options.locator('[data-chart-table]').click()
  await expect(options.locator('[data-chart-table-content]')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(options.locator('[data-chart-table-content]')).toBeHidden()
})

test('F19 the interface loads and applies the shared stylesheet', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 })
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await overview(page, 'mariadb')
  await expect(page.locator('link[rel="stylesheet"]')).toHaveAttribute('href', 'ui-kit.css')
  const kit = await page.request.get(new URL('ui-kit.css', page.url()).href)
  expect(kit.status()).toBe(200)
  expect(kit.headers()['content-type']).toContain('text/css')
  const sheets = await page.evaluate(() => Array.from(document.styleSheets, (sheet) => sheet.href))
  expect(sheets).toEqual([new URL('ui-kit.css', page.url()).href])

  const header = page.locator('header.top')
  await expect(header.locator('button.status')).toHaveAttribute('data-state', 'ok')
  await expect(header).toHaveCSS('display', 'flex')
  await expect(header.locator('nav.tabs a[aria-current="page"]')).toHaveCSS('font-weight', '600')
  await expect(page.locator('.app-layout')).toHaveCSS('position', 'fixed')
  await expect(page.locator('.app-main')).toHaveCSS('overflow-y', 'auto')
  const period = page.locator('.overview .period-control .period-date')
  await expect(period).toBeVisible()
  await expect(period).toHaveCSS('font-variant-numeric', 'tabular-nums')
  const reading = tile(page, 'orp')
  await expect(reading.locator('.reading-primary > .value')).toBeVisible()
  await expect(reading.locator('button.help')).toBeVisible()
  await expect(card(page, 'chart:temperature').locator('button.chart-menu-button')).toBeVisible()
  await expect(await openAccount(page)).toHaveCSS('display', 'grid')
})
