import { test, expect } from '@playwright/test'
import { base, overview, reset, setMode, setRow, tile } from './stack'

test.beforeEach(async () => { await reset() })

test('F5 a controller that does not answer is named on the overview and the errors page', async ({ page }) => {
  await page.goto(base('down'))
  const state = page.locator('.message.device')
  await expect(state).toHaveAttribute('data-state', 'error')
  await expect(state).toContainText('Die Poolsteuerung antwortet nicht')
  await expect(tile(page, 'temperature').locator('.value')).toHaveText('wird gelesen …')
  await page.goto(`${base('down')}/errors`)
  const row = page.locator('table.problems tr[data-subject="device"]')
  await expect(row).toHaveAttribute('data-code', 'device_unreachable')
  await expect(row).toContainText('Poolsteuerung')
})

for (const [mode, code, text] of [
  [{ mode: 'status', status: 500 }, 'device_status', 'mit dem Status 500'],
  [{ mode: 'timeout' }, 'device_timeout', 'nicht innert 3s'],
  [{ mode: 'garbage' }, 'device_unreadable', 'Seite ohne Messwerte']
] as const) {
  test(`F5 a failed read (${code}) keeps the last values, marked as old, and names the cause`, async ({ page }) => {
    await overview(page, 'mariadb')
    await expect(tile(page, 'ph').locator('.value')).toHaveText('7.00')
    await setMode(mode)
    await expect(page.locator('.message.device')).toHaveAttribute('data-state', 'error', { timeout: 60_000 })
    await expect(page.locator('.message.device')).toContainText(text)
    await expect(tile(page, 'ph')).toHaveAttribute('data-state', 'stale')
    await expect(tile(page, 'ph').locator('.note')).toHaveText('Letzter gelesener Wert; die letzte Messung ist fehlgeschlagen.')
    await page.goto(`${base('mariadb')}/errors`)
    await expect(page.locator('table.problems tr[data-subject="device"]')).toHaveAttribute('data-code', code)
    await reset()
    await page.goto(base('mariadb'))
    await expect(page.locator('.message.device')).toHaveAttribute('data-state', 'success', { timeout: 60_000 })
  })
}

test('F5 the errors page lists every value without a number, and none when every value is there', async ({ page }) => {
  await page.goto(`${base('mariadb')}/errors`)
  await expect(page.locator('table.problems tr[data-subject="chlorine"]')).toHaveAttribute('data-code', 'not_available')
  await expect(page.locator('table.problems tr[data-subject="conductivity"]')).toContainText('Leitfähigkeit')
  await expect(page.locator('table.problems tr[data-subject="ph"]')).toHaveCount(0)
  await setRow('Chlorine concentration', '1.20 ppm')
  await setRow('Conductivity', '45 %')
  await overview(page, 'mariadb')
  await expect(tile(page, 'chlorine').locator('.value')).toHaveText('1.20 ppm')
  await expect(tile(page, 'conductivity').locator('.value')).toHaveText('45 %')
  await page.goto(`${base('mariadb')}/errors`)
  await expect(page.locator('[data-errors="empty"]')).toHaveText('Die letzte Messung hat jeden Wert geliefert.')
})
