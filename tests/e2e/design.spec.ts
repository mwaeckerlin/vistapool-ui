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
  await overview(page, 'mariadb')
  const header = page.locator('header.top')
  await expect(header.locator('.brand .name')).toHaveText('VistaPool')
  const logo = header.locator('.brand .mark')
  await expect(logo).toBeVisible()
  const favicon = page.locator('link[rel="icon"]')
  await expect(favicon).toHaveAttribute('type', 'image/png')
  const logoUrl = new URL('mrw-pool.png', page.url()).href
  await expect(logo).toHaveCSS('background-image', `url("${logoUrl}")`)
  await expect(favicon).toHaveJSProperty('href', logoUrl)
  expect(await page.evaluate(async (src) => {
    const image = new Image()
    image.src = src
    await image.decode()
    return image.naturalWidth
  }, logoUrl)).toBe(192)
  await openMenu(page)
  const nav = page.getByRole('navigation', { name: 'Seiten' })
  for (const name of ['Übersicht', 'Steuerung', 'Änderungen', 'Fehler', 'System']) await expect(nav.getByRole('link', { name })).toBeVisible()
  await expect(nav.getByRole('link', { name: 'Übersicht' })).toHaveAttribute('aria-current', 'page')
  // the state of the last read stands in the header on every page
  const status = header.locator('button.status')
  await expect(status).toHaveAttribute('data-state', 'ok')
  await expect(status).toHaveAttribute('title', 'Poolsteuerung antwortet')
  await status.click()
  const panel = page.locator('.status-panel')
  await expect(panel.locator('h2')).toHaveText('Poolsteuerung')
  await expect(panel.locator('.dot[data-state="ok"]')).toContainText('Zuletzt gelesen am')
  await panel.getByRole('link', { name: 'System' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'System' })).toBeVisible()
  await expect(status).toHaveAttribute('data-state', 'ok')
  // without OpenID Connect there is nobody to sign out: the account menu offers no sign-out
  const account = await openAccount(page)
  await expect(account.locator('.account-name')).toContainText('ohne Anmeldung')
  await expect(account.getByRole('button', { name: 'Abmelden' })).toBeHidden()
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
  await openMenu(page)
  await page.getByRole('navigation', { name: 'Seiten' }).getByRole('link', { name: 'Einstellungen' }).click()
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
  // the removed chart comes back from the list of the existing cards
  await page.locator('button.chart-add').click()
  await editor.getByRole('button', { name: 'Messwerte und Vorlagen' }).click()
  await editor.locator('select').first().selectOption('chart:orp')
  await editor.getByRole('button', { name: 'Hinzufügen', exact: true }).click()
  await expect(card(page, 'chart:orp')).toHaveCount(1)
  // the board stays as the user left it in this browser
  await page.reload()
  await expect(card(page, 'custom:1')).toBeVisible()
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

// The header, the headings and controls of the cards and the help come from ui-kit, the shared
// design of Meier Tobler: the stylesheet of this application changes none of them. The test reads
// their computed style and a picture of the header with and without the stylesheet of the
// application. The panel of a card and the large value of a reading card are page rules that
// ui-kit.css does not carry; this application copies them from the Meier Tobler interface.
const SHARED = ['header.top', 'header.top .brand', 'header.top nav.tabs a[aria-current="page"]', 'header.top button.status', 'header.top .account-button',
  '.dashboard-card[data-card="chart:temperature"] .card-title', '.dashboard-card[data-card="chart:temperature"] button.chart-menu-button',
  '.reading-card[data-reading="orp"] button.help', '.message.device']
const PROPERTIES = ['font-family', 'font-size', 'font-weight', 'line-height', 'color', 'background-color', 'border-top-width', 'border-top-style', 'border-top-color',
  'border-top-left-radius', 'padding-top', 'padding-left', 'box-shadow', 'text-transform', 'letter-spacing']

async function styles (page: Page): Promise<Record<string, Record<string, string>>> {
  return page.evaluate(([selectors, properties]) => Object.fromEntries(selectors.map((selector) => {
    const element = document.querySelector(selector)
    if (!element) return [selector, { missing: 'true' }]
    const style = getComputedStyle(element)
    return [selector, Object.fromEntries(properties.map((p) => [p, style.getPropertyValue(p)]))]
  })), [SHARED, PROPERTIES] as const)
}

async function applicationStyle (page: Page, on: boolean): Promise<void> {
  await page.evaluate((enabled) => {
    const link = document.querySelector<HTMLLinkElement>('link[rel="stylesheet"][href="style.css"]')
    if (!link) throw new Error('the stylesheet of the application is missing')
    link.disabled = !enabled
    return new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)))
  }, on)
}

test('F19 the shared elements look as ui-kit draws them, in Chromium and in Firefox', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 })
  // ui-kit.css fades the colours of a button within 150ms, and with reduced motion at once: the
  // status button changes its state after the start, so a reading during the fade would compare
  // two steps of it
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await overview(page, 'mariadb')
  await expect(page.locator('link[rel="stylesheet"][href="ui-kit.css"]')).toHaveCount(1)
  const kit = await page.request.get(`${base('mariadb')}/ui-kit.css`)
  expect(kit.status()).toBe(200)
  expect(kit.headers()['content-type']).toContain('text/css')
  const header = page.locator('header.top')
  const status = header.locator('button.status')
  await expect(status).toHaveAttribute('data-state', 'ok')
  // without the page layout of the application the document scrolls; a scroll bar would narrow
  // the header in one of the two pictures
  // the page layout decides whether Chromium draws the header on a layer of its own, and text on
  // such a layer gets other edges; a layer of its own in both pictures compares the design alone
  await page.evaluate(() => {
    document.documentElement.style.overflow = 'hidden'
    document.querySelector<HTMLElement>('header.top')?.style.setProperty('will-change', 'transform')
  })
  const box = async (): Promise<string> => JSON.stringify({ box: await header.boundingBox(), layout: await header.getAttribute('data-layout') })
  const withApplication = await styles(page)
  const boxWith = await box()
  const pictureWith = await header.screenshot({ animations: 'disabled', caret: 'hide' })
  await applicationStyle(page, false)
  const kitOnly = await styles(page)
  const boxKit = await box()
  const pictureKit = await header.screenshot({ animations: 'disabled', caret: 'hide' })
  await applicationStyle(page, true)
  for (const selector of SHARED) expect(withApplication[selector], selector).toEqual(kitOnly[selector])
  for (const selector of SHARED) expect(withApplication[selector].missing, selector).toBeUndefined()
  expect(boxWith, 'the header has the same place, size and layout without the stylesheet of the application').toBe(boxKit)
  if (!pictureWith.equals(pictureKit)) {
    await test.info().attach('header with the stylesheet of the application', { body: pictureWith, contentType: 'image/png' })
    await test.info().attach('header with ui-kit.css alone', { body: pictureKit, contentType: 'image/png' })
  }
  expect(pictureWith.equals(pictureKit), 'the header looks the same without the stylesheet of the application').toBe(true)
})
