import { test, expect } from '@playwright/test'
import { base, overview, reset, setMode, setRow, tile } from './stack'

test.beforeEach(async () => { await reset() })

test('F5 a controller that does not answer is named on the overview and the errors page', async ({ page }) => {
  await page.goto(base('down'))
  const state = page.locator('header.top button.status')
  await expect(state).toHaveAttribute('data-state', 'error')
  await expect(page.locator('main').getByText('Die Poolsteuerung antwortet nicht', { exact: false })).toBeHidden()
  await state.click()
  await expect(page.locator('.status-panel .dot[data-state="error"]')).toContainText('Die Poolsteuerung antwortet nicht')
  await expect(tile(page, 'temperature')).toHaveCount(0)
  await page.goto(`${base('down')}/errors`)
  const row = page.locator('table.problems tr[data-subject="device"]')
  await expect(row).toHaveAttribute('data-code', 'device_unreachable')
  await expect(row).toContainText('Poolsteuerung')
  await expect(page.locator('.errors-page').getByText('Fehlgeschlagene Abfragen und unlesbare Messwerte.', { exact: true })).toHaveCount(0)
})

for (const [mode, code, text] of [
  [{ mode: 'status', status: 500 }, 'device_status', 'mit dem Status 500'],
  [{ mode: 'timeout' }, 'device_timeout', 'nicht innert 3s'],
  [{ mode: 'garbage' }, 'device_unreadable', 'Seite ohne Messwerte']
] as const) {
  test(`F5 a failed read (${code}) keeps the last values, marked as old, and names the cause`, async ({ page }) => {
    await overview(page, 'live')
    await expect(tile(page, 'ph').locator('.value')).toHaveText('7.00')
    await setMode(mode)
    const status = page.locator('header.top button.status')
    await expect(status).toHaveAttribute('data-state', 'error', { timeout: 60_000 })
    await status.click()
    await expect(page.locator('.status-panel .dot[data-state="error"]')).toContainText(text)
    await status.click()
    await expect(tile(page, 'ph')).toHaveAttribute('data-state', 'stale')
    const diagnostic = tile(page, 'ph').locator('.reading-diagnostic')
    await diagnostic.getByRole('button').first().click()
    await expect(diagnostic).toContainText('Letzter gelesener Wert; die letzte Messung ist fehlgeschlagen.')
    await page.goto(`${base('live')}/errors`)
    const failure = page.locator('table.problems tr[data-subject="device"]')
    await expect(failure).toHaveAttribute('data-code', code)
    await reset()
    await expect(failure).toHaveCount(0)
    await expect(status).toHaveAttribute('data-state', 'ok', { timeout: 60_000 })
  })
}

test('F5 the errors page lists unreadable measurements and omits absent sensors', async ({ page }) => {
  await page.goto(`${base('live')}/errors`)
  await expect(page.locator('[data-errors="empty"]')).toHaveText('Keine Messfehler.')
  await setRow('Chlorine concentration', 'error')
  await expect(page.locator('table.problems tr[data-subject="chlorine"]')).toHaveAttribute('data-code', 'unreadable')
  await expect(page.locator('table.problems tr[data-subject="conductivity"]')).toHaveCount(0)
  await setRow('Chlorine concentration', '1.20 ppm')
  await setRow('Conductivity', '45 %')
  await expect(page.locator('[data-errors="empty"]')).toHaveText('Keine Messfehler.')
  await overview(page, 'live')
  await expect(tile(page, 'chlorine').locator('.value')).toHaveText('1.20 ppm')
  await expect(tile(page, 'conductivity').locator('.value')).toHaveText('45 %')
})
