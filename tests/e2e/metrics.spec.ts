import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { test, expect } from '@playwright/test'
import { base, fake, metricsAddress, metricsToken, requests, reset, setMode } from './stack'

const setModbusMode = async (mode: string): Promise<void> => { await fake('modbus/mode', 'POST', { mode }) }
const setCloudMode = async (mode: string): Promise<void> => { await fake('cloud/mode', 'POST', { mode }) }

/** The time the fake was reset; a read that started later reads the reset page. */
let resetAt = 0
test.beforeEach(async () => {
  await reset()
  resetAt = Date.now() / 1000
})

/** Scrapes until the service has read the controller after the reset of the fake. */
const freshRead = async (): Promise<string> => scrapeUntil('vistapool_last_successful_poll_timestamp_seconds', (v) => (v ?? 0) > resetAt)

const scrape = async (token: string | null = metricsToken()): Promise<Response> =>
  fetch(metricsAddress(), { headers: token === null ? {} : { authorization: `Bearer ${token}` } })

/** The value of a sample line, or undefined when the exposition has none. */
const sample = (text: string, series: string): number | undefined => {
  const line = text.split('\n').find((l) => l.startsWith(`${series} `))
  return line === undefined ? undefined : Number(line.slice(series.length + 1))
}

/** Scrapes until a sample has the expected value; the recorder reads every 2s, a read waits up to 3s. */
async function scrapeUntil (series: string, check: (value: number | undefined) => boolean): Promise<string> {
  let text = ''
  await expect(async () => {
    text = await (await scrape()).text()
    expect(check(sample(text, series)), `${series} in\n${text}`).toBe(true)
  }).toPass({ timeout: 60_000, intervals: [1_000] })
  return text
}

test('F8 the metrics listener answers only with the token and names every value of the status page', async () => {
  expect((await scrape(null)).status).toBe(401)
  expect((await scrape('wrong')).status).toBe(401)
  const answer = await scrape()
  expect(answer.status).toBe(200)
  expect(answer.headers.get('content-type')).toBe('text/plain; version=0.0.4; charset=utf-8')
  const text = await freshRead()
  expect(sample(text, 'vistapool_ph')).toBe(7)
  expect(sample(text, 'vistapool_device_reachable')).toBe(1)
  expect(sample(text, 'vistapool_water_temperature_celsius')).toBe(28.2)
  expect(sample(text, 'vistapool_orp_millivolts')).toBe(7.47)
  expect(sample(text, 'vistapool_chlorine_ppm')).toBeUndefined()
  expect(sample(text, 'vistapool_reading_missing{reading="chlorine"}')).toBe(1)
  expect(sample(text, 'vistapool_reading_missing{reading="ph"}')).toBe(0)
  expect(sample(text, 'vistapool_recorder_interval_seconds')).toBe(2)
  expect(sample(text, 'vistapool_last_successful_poll_timestamp_seconds')).toBeGreaterThan(Date.now() / 1000 - 60)
  expect(sample(text, 'vistapool_recorder_last_write_timestamp_seconds')).toBeGreaterThan(Date.now() / 1000 - 3600)
  for (const reason of ['unreachable', 'timeout', 'http', 'parse']) expect(sample(text, `vistapool_poll_errors_total{reason="${reason}"}`)).toBeGreaterThanOrEqual(0)
  expect(text).toMatch(/^vistapool_ui_build_info\{version="\d+\.\d+\.\d+"\} 1$/m)
  for (const family of text.split('\n').filter((l) => l.startsWith('# TYPE ')).map((l) => l.split(' ')[2])) {
    expect(text.indexOf(`# HELP ${family} `), family).toBeLessThan(text.indexOf(`# TYPE ${family} `))
  }
  // both optional sources are on in this variant, each with its state
  const sources = await scrapeUntil('vistapool_source_reachable{source="cloud"}', (v) => v === 1)
  for (const source of ['modbus', 'cloud']) {
    expect(sample(sources, `vistapool_source_enabled{source="${source}"}`)).toBe(1)
    expect(sample(sources, `vistapool_source_reachable{source="${source}"}`)).toBe(1)
    expect(sample(sources, `vistapool_source_last_successful_poll_timestamp_seconds{source="${source}"}`)).toBeGreaterThan(Date.now() / 1000 - 60)
    expect(sample(sources, `vistapool_source_poll_errors_total{source="${source}",reason="timeout"}`)).toBeGreaterThanOrEqual(0)
  }
  // the captured exposition is the fixture for Prometheus rules and dashboards; one browser writes
  // it, and only where the series differ from the stored capture, so new sample values alone leave
  // the checkout unchanged
  const fixture = 'tests/fixtures/metrics-exposition.txt'
  const series = (text: string): string => text.split('\n').map((l) => l.startsWith('#') ? l : l.replace(/ \S+$/, '')).join('\n')
  if (test.info().project.name === 'chromium') {
    const stored = existsSync(fixture) ? readFileSync(fixture, 'utf8') : ''
    if (series(stored) !== series(sources)) writeFileSync(fixture, sources)
    expect(series(readFileSync(fixture, 'utf8')), 'the stored exposition has the series of this one').toBe(series(sources))
  }
  // the metrics are served on their own port only: the interface port answers with its page
  const page = await fetch(`${base('mariadb')}/metrics`)
  expect(await page.text()).not.toContain('# TYPE')
})

test('F8 a failed read clears the values, counts its reason and tells whether the controller answered', async () => {
  const before = await scrapeUntil('vistapool_device_reachable', (v) => v === 1)
  const http = sample(before, 'vistapool_poll_errors_total{reason="http"}') ?? 0
  await setModbusMode('exception')
  await setCloudMode('unauthorized')
  await setMode({ mode: 'status', status: 500 })
  let text = await scrapeUntil('vistapool_poll_errors_total{reason="http"}', (v) => (v ?? 0) > http)
  expect(sample(text, 'vistapool_device_reachable')).toBe(1)
  expect(sample(text, 'vistapool_ph')).toBeUndefined()
  expect(sample(text, 'vistapool_reading_missing{reading="ph"}')).toBeUndefined()
  const timeouts = sample(text, 'vistapool_poll_errors_total{reason="timeout"}') ?? 0
  await setMode({ mode: 'timeout' })
  text = await scrapeUntil('vistapool_poll_errors_total{reason="timeout"}', (v) => (v ?? 0) > timeouts)
  expect(sample(text, 'vistapool_device_reachable')).toBe(0)
  await reset()
  await scrapeUntil('vistapool_ph', (v) => v === 7)
})

test('F12 F14 F15 a source that fails is named in its metrics and on the system page with its cause', async ({ page }) => {
  await scrapeUntil('vistapool_source_reachable{source="modbus"}', (v) => v === 1)
  const before = await scrapeUntil('vistapool_source_reachable{source="cloud"}', (v) => v === 1)
  const rejected = sample(before, 'vistapool_source_poll_errors_total{source="modbus",reason="rejected"}') ?? 0
  const unauthorized = sample(before, 'vistapool_source_poll_errors_total{source="cloud",reason="unauthorized"}') ?? 0
  await setModbusMode('exception')
  await setCloudMode('unauthorized')
  await scrapeUntil('vistapool_source_poll_errors_total{source="modbus",reason="rejected"}', (v) => (v ?? 0) > rejected)
  const text = await scrapeUntil('vistapool_source_poll_errors_total{source="cloud",reason="unauthorized"}', (v) => (v ?? 0) > unauthorized)
  // both answered, with a refusal
  expect(sample(text, 'vistapool_source_reachable{source="modbus"}')).toBe(1)
  expect(sample(text, 'vistapool_device_reachable')).toBe(1)
  // the system page names the source and the refusal, never the controller
  await page.goto(`${base('mariadb')}/system`)
  const modbus = page.locator('section[data-source="modbus"]')
  await expect(modbus.locator('[data-field="state"]')).toContainText('Die Quelle «Modbus» hat die Anfrage abgelehnt: Modbus exception 4: server device failure')
  await expect(modbus.locator('[data-field="reachable"]')).toHaveText('Ja')
  await expect(page.locator('section[data-source="cloud"] [data-field="state"]')).toContainText('Die Quelle «Vistapool-Cloud» hat die Anmeldung des Kontos abgelehnt.')
  await expect(page.locator('.sources')).not.toContainText('Poolsteuerung')
  await reset()
})

test('F1 F13 the service only reads the controller: one GET of its root per read, never a write', async () => {
  await freshRead()
  const received = await requests()
  expect(received.length).toBeGreaterThan(0)
  expect(received.filter((r) => r.method !== 'GET' || r.path !== '/')).toEqual([])
})
