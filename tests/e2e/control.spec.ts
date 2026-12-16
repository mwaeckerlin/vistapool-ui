import { test, expect, type Page } from '@playwright/test'
import { base, csrf, fake, overview, reset, setMode, tile } from './stack'

test.beforeEach(async () => { await reset() })

test('F15 cloud measurements reach the overview without a Wi-Fi module', async ({ page }) => {
  await overview(page, 'cloud')
  await expect(tile(page, 'ph').locator('.value')).toHaveText('7.20')
  await expect(page.locator('header.top .status')).toHaveAttribute('data-state', 'ok')
  const problems = await (await page.request.get(`${base('cloud')}/api/problems`)).json()
  expect(problems.problems).toEqual([])
  await page.goto(`${base('cloud')}/system`)
  await expect(page.locator('[data-document="device"] [data-field="device_url"]')).toHaveText('http://fake:8082/functions')
  const measurements = page.locator('[data-source="cloud"] .source-measurements')
  await measurements.getByText('Messwerte', { exact: true }).click()
  await expect(measurements.locator('[data-source-measurement="ph"]')).toHaveText('verfügbar')
  await expect(measurements.locator('[data-source-measurement="chlorine"]')).toHaveText('nicht verfügbar')
})

test('F14 F15 the overview continues with another source after the local status page fails', async ({ page }) => {
  await overview(page, 'mariadb')
  await expect(tile(page, 'ph').locator('.value')).toHaveText('7.00')
  await setMode({ mode: 'status', status: 500 })
  await expect(tile(page, 'ph').locator('.value')).toHaveText('7.20')
  await expect(page.locator('header.top .status')).toHaveAttribute('data-state', 'ok')
})

/** The row of a point in the section of a source on the page «Steuerung». */
const row = (page: Page, source: string, point: string) => page.locator(`section[data-source="${source}"] tr[data-point="${point}"]`)
const value = (page: Page, source: string, point: string) => row(page, source, point).locator('.value-line > .text')

async function control (page: Page): Promise<void> {
  await page.goto(`${base('mariadb')}/control`)
  await expect(page.getByRole('heading', { level: 1, name: 'Steuerung' })).toBeVisible()
  await expect(value(page, 'modbus', 'ph_high')).toHaveText('7.50')
  await expect(value(page, 'cloud', 'ph_high')).toHaveText('7.50')
}

/** Writes a value through the editor of a row and confirms it. */
async function write (page: Page, source: string, point: string, fill: (r: ReturnType<typeof row>) => Promise<void>): Promise<void> {
  const r = row(page, source, point)
  await r.locator('[data-action="edit"]').click()
  await expect(r.locator('.editor :is(input, select)')).toBeFocused()
  await fill(r)
  await r.getByRole('button', { name: 'Speichern', exact: true }).click()
  const confirm = r.getByRole('button', { name: 'Bestätigen' })
  await expect(confirm).toBeFocused()
  await confirm.click()
}

test('F14 F15 the page names the values both sources read', async ({ page }) => {
  await control(page)
  await expect(page.getByRole('button', { name: 'Neu laden', exact: true })).toHaveCount(0)
  for (const source of ['modbus', 'cloud']) {
    await expect(page.locator(`section[data-source="${source}"] [data-source-state="success"]`)).toBeHidden()
    await expect(value(page, source, 'ph')).toHaveText('7.20')
    await expect(value(page, source, 'orp')).toHaveText('752 mV')
    await expect(row(page, source, 'chlorine')).toHaveCount(0)
    await expect(value(page, source, 'filtration_mode')).toHaveText('Automatisch')
    await expect(value(page, source, 'filtration_timer1_start')).toHaveText('08:30')
    await expect(value(page, source, 'filtration_timer1_stop')).toHaveText('16:30')
    await expect(value(page, source, 'aux1')).toHaveText('Ein')
    await expect(value(page, source, 'light')).toHaveText('Aus')
    // a measurement has no editor
    await expect(row(page, source, 'ph').locator('[data-action="edit"]')).toHaveCount(0)
    await expect(row(page, source, 'ph_high').locator('[data-action="edit"] svg.icon')).toBeVisible()
  }
  await expect(value(page, 'modbus', 'chlorine_setpoint')).toHaveText('1.50 ppm')
  await expect(row(page, 'cloud', 'chlorine_setpoint')).toHaveCount(0)
  await fake('modbus/registers', 'POST', { table: 'holding', address: 0x0504, value: 745 })
  await expect(value(page, 'modbus', 'ph_high')).toHaveText('7.45')
  await expect(value(page, 'cloud', 'ph_high')).toHaveText('7.50')
})

test('F14 a Modbus write asks for confirmation, is read back and enters the change log', async ({ page }) => {
  await control(page)
  await write(page, 'modbus', 'ph_high', async (r) => { await r.locator('input').fill('7,4') })
  await expect(row(page, 'modbus', 'ph_high').locator('.message.success')).toHaveText('Gespeichert. Die Poolsteuerung meldet jetzt: 7.40')
  await page.keyboard.press('Escape')
  await expect(value(page, 'modbus', 'ph_high')).toHaveText('7.40')
  const registers = await fake('modbus')
  expect(registers.holding[String(0x0504)]).toBe(740)
  const written = registers.writes.map((w: { address: number }) => w.address)
  expect(written.slice(-3)).toEqual([0x0504, 0x02F0, 0x02F5])
  await page.goto(`${base('mariadb')}/changes`)
  const entry = page.locator('table.changes tbody tr').first()
  await expect(entry).toHaveAttribute('data-setting', 'modbus.ph_high')
  await expect(entry.locator('th')).toContainText('pH-Sollwert oben · Modbus')
  await expect(entry.locator('.change')).toHaveText('7.50 → 7.40')
  await expect(entry.locator('.user')).toHaveText('ohne Anmeldung')
})

test('F14 a Modbus write of a filtration time keeps the other end of the timer', async ({ page }) => {
  await control(page)
  await write(page, 'modbus', 'filtration_timer1_start', async (r) => { await r.locator('input[type="time"]').fill('09:00') })
  await expect(row(page, 'modbus', 'filtration_timer1_start').locator('.message.success')).toContainText('09:00')
  const registers = await fake('modbus')
  expect([registers.holding[String(0x0435)], registers.holding[String(0x043B)]]).toEqual([32400, 27000])
})

test('F15 a cloud write switches the light with the branch of the pool document', async ({ page }) => {
  await control(page)
  await write(page, 'cloud', 'light', async (r) => { await r.getByRole('switch').check() })
  await expect(row(page, 'cloud', 'light').locator('.message.success')).toHaveText('Gespeichert. Die Poolsteuerung meldet jetzt: Ein')
  const cloud = await fake('cloud')
  const command = cloud.commands.at(-1)
  expect([command.operation, command.gateway, command.poolId]).toEqual(['WRP', 'fake-gateway', 'fake-pool'])
  expect(JSON.parse(command.changes)).toEqual({ light: { status: 1, mode: 0 } })
})

test('F14 F15 a value outside its bounds is refused before anything is sent', async ({ page }) => {
  await control(page)
  const before = (await fake('modbus')).writes.length
  const r = row(page, 'modbus', 'orp_setpoint')
  await r.locator('[data-action="edit"]').click()
  await r.locator('input').fill('1200')
  await r.getByRole('button', { name: 'Speichern', exact: true }).click()
  await expect(r.locator('.message.error')).toHaveText('Der Wert liegt über dem Maximum 1000.')
  expect((await fake('modbus')).writes.length).toBe(before)
})

test('F14 F15 a write is refused while its source is off', async ({ page }) => {
  await page.goto(`${base('postgres')}/control`)
  await expect(page).toHaveURL(`${base('postgres')}/system`)
  await expect(page.getByRole('heading', { level: 1, name: 'System' })).toBeVisible()
  await expect(page.locator('header.top nav.tabs a[href$="/control"]')).toHaveCount(0)
  for (const source of ['modbus', 'cloud']) {
    await expect(page.locator(`section.sources [data-source="${source}"] [data-field="state"]`)).toHaveText('Nicht eingerichtet')
  }
  for (const source of ['modbus', 'cloud']) {
    const answer = await page.request.post(`${base('postgres')}/api/sources/${source}/points/light`, { headers: { 'x-csrf-token': await csrf(page, base('postgres')) }, data: { value: true } })
    expect(answer.status()).toBe(409)
    expect((await answer.json()).code).toBe('source_off')
  }
  expect((await fake('modbus')).writes).toEqual([])
  expect((await fake('cloud')).commands).toEqual([])
})

test('F14 F15 the system page names the state of both sources', async ({ page }) => {
  await page.goto(`${base('mariadb')}/system`)
  await expect(page.locator('section.sources [data-source="modbus"] [data-field="address"]')).toHaveText('fake:5020 unit 1')
  await expect(page.locator('section.sources [data-source="cloud"] [data-field="address"]')).toHaveText('http://fake:8082/functions')
  await page.goto(`${base('postgres')}/system`)
  await expect(page.locator('section.sources [data-source="modbus"] [data-field="state"]')).toHaveText('Nicht eingerichtet')
})
