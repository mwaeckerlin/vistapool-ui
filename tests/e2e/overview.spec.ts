import { test, expect, type Page } from '@playwright/test'
import { base, card, chart, chartTable, freshRead, overview, removeRow, requests, reset, setRow, tile } from './stack'

/** The time the fake was reset; a read that started later reads the reset page. */
let resetAt = 0
test.beforeEach(async () => {
  await reset()
  resetAt = Date.now() / 1000
})

async function recordTemperature (page: Page, value: number) {
  const after = Math.floor(Date.now() / 1000)
  const incoming = page.waitForResponse(async response => {
    if (new URL(response.url()).pathname !== '/api/history' || !response.ok()) return false
    const history = await response.json()
    return history.resolution === 'raw' &&
      (history.series.temperature?.some((point: { t: number, v: number }) => point.t >= after && point.v === value) ?? false)
  })
  await setRow('Temperature', `${value} &#176;C`, 'fakeHistory')
  await incoming
}

async function recordedTemperatures (page: Page) {
  const end = Math.floor(Date.now() / 1000) + 1
  const response = await page.request.get(`${base('history')}/api/history?series=temperature&from=${end - 86400}&to=${end}`)
  expect(response.ok()).toBe(true)
  const history = await response.json()
  expect(history.resolution).toBe('raw')
  return (history.series.temperature as Array<{ v: number | null }>).map(point => point.v)
}

test('F1 F2 the overview shows local readings and supplements them from other sources', async ({ page }) => {
  await overview(page, 'mariadb')
  await expect(tile(page, 'temperature').locator('.value')).toHaveText('28.2 °C')
  await expect(tile(page, 'ph').locator('.value')).toHaveText('7.00')
  await expect(tile(page, 'orp').locator('.value')).toHaveText('7.47 mV')
  await expect(tile(page, 'conductivity').locator('.value')).toHaveText('45 %')
  await expect(tile(page, 'chlorine')).toHaveCount(0)
  await expect(tile(page, 'temperature')).toHaveAttribute('data-state', 'ok')
  const status = page.locator('header.top button.status')
  await expect(status).toHaveAttribute('data-state', 'ok')
  await status.click()
  await expect(page.locator('.status-panel .dot[data-state="ok"]')).toContainText('Zuletzt gelesen am')
  // the browser never talks to the controller: every request the fake received is a GET of its root
  for (const r of await requests()) expect([r.method, r.path]).toEqual(['GET', '/'])
})

test('F1 F2 unavailable measurements disappear and return after the next successful read', async ({ page, context }) => {
  await overview(page, 'live')
  const system = await context.newPage()
  await system.goto(`${base('live')}/system`)
  const availability = (reading: string) => system.locator(`[data-measurement="${reading}"]`)
  await expect(availability('orp')).toHaveAttribute('data-availability', 'available')
  await expect(availability('chlorine')).toHaveAttribute('data-availability', 'unavailable')
  await setRow('Temperature', '27.4 &deg;C')
  await setRow('pH', '7,35')
  await removeRow('ORP')
  await setRow('Chlorine concentration', 'error')
  await expect(tile(page, 'temperature').locator('.value')).toHaveText('27.4 °C')
  await expect(tile(page, 'ph').locator('.value')).toHaveText('7.35')
  await expect(tile(page, 'orp')).toHaveCount(0)
  await expect(card(page, 'chart:orp')).toHaveCount(0)
  await expect(availability('orp')).toHaveAttribute('data-availability', 'unavailable')
  await expect(availability('chlorine')).toHaveAttribute('data-availability', 'unreadable')
  await setRow('Chlorine concentration', '1.20 ppm')
  await setRow('ORP', '7.00 mV')
  await expect(tile(page, 'orp').locator('.value')).toHaveText('7.00 mV')
  await expect(card(page, 'chart:orp')).toBeVisible()
  await expect(tile(page, 'chlorine').locator('.value')).toHaveText('1.20 ppm')
  await expect(card(page, 'chart:chlorine')).toBeVisible()
  await expect(availability('chlorine')).toHaveAttribute('data-availability', 'available')
})

// The history variant has its own controller and MariaDB database.
// The browsers in one run share its recorded samples.
test('F3 F4 the recorded history draws a chart per value for every period', async ({ page }) => {
  await reset('fakeHistory')
  await overview(page, 'history')
  await expect.poll(async () => (await recordedTemperatures(page)).at(-1)).toBe(28.2)
  await recordTemperature(page, 29)
  await expect(tile(page, 'temperature').locator('.value')).toHaveText('29.0 °C')
  const range = page.getByRole('group', { name: 'Zeitraum', exact: true })
  await expect(range.getByRole('button', { name: '24 Stunden', exact: true })).toHaveAttribute('aria-pressed', 'true')
  const periods: Array<[string, number, string]> = [['7 Tage', 7 * 86400, 'aggregate'], ['30 Tage', 30 * 86400, 'aggregate'], ['1 Jahr', 365 * 86400, 'aggregate'], ['24 Stunden', 86400, 'raw']]
  for (const [label, span, resolution] of periods) {
    // the answer of this period: the page also reads the history of the chosen period at every round
    const answer = page.waitForResponse((r) => {
      const url = new URL(r.url())
      return url.pathname.endsWith('/api/history') && r.status() === 200 && Math.abs(Number(url.searchParams.get('to')) - Number(url.searchParams.get('from')) - span) <= 2
    })
    await range.getByRole('button', { name: label }).click()
    const response = await answer
    const history = await response.json()
    expect(history.resolution).toBe(resolution)
    await expect(range.getByRole('button', { name: label })).toHaveAttribute('aria-pressed', 'true')
    if (resolution === 'aggregate') await expect(page.locator('.page-head .source')).toHaveText('Aufgezeichneter Verlauf, Mittelwerte über 15 Minuten.')
    const { searchParams } = new URL(response.url())
    const from = Number(searchParams.get('from'))
    const to = Number(searchParams.get('to'))
    const points = (history.series.temperature as Array<{ t: number, v: number | null, min?: number | null, max?: number | null }>)
      .filter(({ t }) => resolution === 'aggregate' ? t + 450 > from && t - 450 < to : t >= from && t < to)
    const minima = points.map(point => point.min ?? point.v).filter((value): value is number => value != null)
    const maxima = points.map(point => point.max ?? point.v).filter((value): value is number => value != null)
    const low = Math.min(...minima)
    const high = Math.max(...maxima)
    expect(low).toBeLessThanOrEqual(29)
    expect(high).toBeGreaterThanOrEqual(29)
    await expect(tile(page, 'temperature').locator('[data-extrema-for="temperature"] dd'))
      .toHaveText([`${high.toFixed(1)} °C`, `${low.toFixed(1)} °C`])
  }
  for (const reading of ['temperature', 'ph', 'orp']) {
    const figure = chart(page, reading)
    const path = figure.locator('path.series')
    await expect(figure).toBeVisible()
    await expect(path).toHaveCount(1)
    await expect(path).toHaveAttribute('d', /^M/)
  }
  await expect(card(page, 'chart:chlorine')).toHaveCount(0)
  await page.evaluate(() => document.fonts.ready.then(() => undefined))
  const tops = await chart(page, 'ph').or(chart(page, 'orp')).evaluateAll(figures => Object.fromEntries(figures.map(figure => {
    const body = figure.closest('.card-body')!
    const key = body.closest('[data-card]')!.getAttribute('data-card')!
    return [key, figure.getBoundingClientRect().top - body.getBoundingClientRect().top] as const
  })))
  expect(tops['chart:orp'], 'pH and ORP charts start at the same offset within their cards').toBeCloseTo(tops['chart:ph'], 0)
  // the table of a chart, in the menu of its card, names the recorded values
  const table = await chartTable(page, 'chart:temperature')
  await expect(table.locator('td').filter({ hasText: '29.0' }).first()).toBeVisible()
  await page.keyboard.press('Escape')

  const earlier = range.getByRole('button', { name: 'Früher', exact: true })
  const later = range.getByRole('button', { name: 'Später', exact: true })
  await expect(later).toBeDisabled()
  await earlier.click()
  await expect(later).toBeEnabled()
  await later.click()
  await expect(later).toBeDisabled()

  await range.getByRole('button', { name: 'Eigener Zeitraum', exact: true }).click()
  const selected = page.waitForResponse(response => {
    const url = new URL(response.url())
    return url.pathname.endsWith('/api/history') && Number(url.searchParams.get('from')) === Date.parse('2020-01-01T23:00:00Z') / 1000
      && Number(url.searchParams.get('to')) === Date.parse('2020-01-02T23:00:00Z') / 1000
  })
  await range.getByLabel('Bis', { exact: true }).fill('2020-01-02')
  expect((await selected).ok()).toBe(true)
  await expect(range.getByLabel('Von', { exact: true })).toHaveValue('2020-01-02')
  await expect(range.locator('.period-date time')).toHaveAttribute('datetime', '2020-01-02')
})

test('F3 the same measurement name is editable in the legend and in System and can be reset', async ({ page }) => {
  await overview(page, 'history')
  const legend = chart(page, 'temperature').locator('.chart-ends [data-edit-label="temperature"]')
  await expect(legend).toHaveText('Wassertemperatur')
  await legend.click()
  const editor = page.locator('input[data-label-input="temperature"]')
  await expect(editor).toHaveValue('Wassertemperatur')
  await editor.fill('Beckentemperatur')
  await editor.press('Enter')
  await expect(legend).toHaveText('Beckentemperatur')
  await expect(legend).toBeFocused()

  await page.goto(`${base('history')}/system`)
  const system = page.locator('[data-document="measurements"] [data-edit-label="temperature"]')
  await expect(system).toHaveText('Beckentemperatur')
  await system.click()
  await expect(editor).toHaveValue('Beckentemperatur')
  await editor.fill('')
  await editor.press('Enter')
  await expect(system).toHaveText('Wassertemperatur')
  await overview(page, 'history')
  await expect(legend).toHaveText('Wassertemperatur')
})

test('F3 a live redraw waits for table and download controls to finish their native press', async ({ page }) => {
  await reset('fakeHistory')
  await overview(page, 'history')
  const slot = card(page, 'chart:temperature')
  const figure = chart(page, 'temperature')
  await expect(figure.locator('svg').first()).toBeVisible()
  await slot.locator('button.chart-menu-button').click()
  const tableButton = slot.locator('[data-chart-table]')
  const table = slot.locator('[data-chart-table-content]')
  const recorded = new Set((await recordedTemperatures(page)).map(value => value?.toFixed(1)))
  const markers = Array.from({ length: 150 }, (_, i) => (300 + i) / 10)
    .filter(value => !recorded.has(value.toFixed(1))).slice(0, 2)
  expect(markers).toHaveLength(2)
  const [pointerValue, keyValue] = markers
  const updateHistory = async (value: number) => {
    await recordTemperature(page, value)
    await page.evaluate(() => new Promise<void>(done => requestAnimationFrame(() => requestAnimationFrame(() => done()))))
  }

  await tableButton.hover()
  const original = await figure.elementHandle()
  await page.mouse.down()
  try {
    await updateHistory(pointerValue)
    expect(await original?.evaluate(element => element.isConnected)).toBe(true)
  } finally {
    await page.mouse.up()
    await original?.dispose()
  }
  await expect(table.getByRole('cell', { name: pointerValue.toFixed(1), exact: true }).first()).toBeVisible()

  const button = table.locator('[data-chart-download]')
  const updatedCells = table.getByRole('cell', { name: keyValue.toFixed(1), exact: true })
  await expect(updatedCells).toHaveCount(0)
  await button.focus()
  const download = page.waitForEvent('download')
  await page.keyboard.down('Space')
  try {
    await updateHistory(keyValue)
    await expect(button).toBeFocused()
    await expect(updatedCells).toHaveCount(0)
  } finally {
    await page.keyboard.up('Space')
  }
  expect((await download).suggestedFilename()).toBe('chart.csv')
  await expect(button).toBeFocused()
  await expect(updatedCells.first()).toBeVisible()
})

test('F3 without a database the charts show the values read since the page opened', async ({ page }) => {
  // the page draws the reads from its opening on; the first one it gets is a read of the reset page
  await freshRead(page, 'live', resetAt)
  await overview(page, 'live')
  await expect(page.locator('fieldset.range')).toHaveCount(0)
  await expect(card(page, 'chart:chlorine')).toHaveCount(0)
  await setRow('Temperature', '30.5 &#176;C')
  await expect(tile(page, 'temperature').locator('.value')).toHaveText('30.5 °C')
  await expect(chart(page, 'temperature').locator('path.series')).toHaveCount(1)
  await page.goto(`${base('live')}/system`)
  await expect(page.locator('[data-recorder="inactive"]')).toBeVisible()
})

test('F2 every text of the overview reads in German and nothing scrolls sideways at 400 px', async ({ page }) => {
  await page.setViewportSize({ width: 400, height: 900 })
  await overview(page, 'mariadb')
  await expect(page.locator('body')).not.toContainText('⟦')
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)
  expect(overflow).toBeLessThanOrEqual(0)
  await expect(chart(page, 'temperature').locator('svg[data-drawing]').first()).toHaveAttribute('data-drawing', 'narrow')
})
