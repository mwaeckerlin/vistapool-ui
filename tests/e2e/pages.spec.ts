import { test, expect } from '@playwright/test'
import { base, card, fake, openAccount, overview, reset, tile } from './stack'

test.beforeEach(async () => { await reset() })

test('F12 the system page names the controller, its source and the recording', async ({ page }) => {
  await overview(page, 'mariadb')
  await (await openAccount(page)).getByRole('link', { name: 'System' }).click()
  await expect(page.locator('[data-field="device_url"]')).toHaveText('http://fake:8080')
  await expect(page.locator('[data-field="source"]')).toHaveText('Statusseite')
  await expect(page.locator('[data-field="node_uuid"]')).toHaveText('004000344D46500320383432')
  await expect(page.locator('[data-field="version"]')).toHaveText(/^\d+\.\d+\.\d+$/)
  await expect(page.locator('[data-recorder="active"] [data-state]')).toHaveText('Aktiv')
})

test('F12 F14 the system page names whether each source answers and lists every register of the gateway', async ({ page }) => {
  const modbus = page.locator('section[data-source="modbus"]')
  const opening = page.waitForEvent('websocket', socket => new URL(socket.url()).pathname.endsWith('/api/live'))
  await page.goto(`${base('mariadb')}/system`)
  const live = await opening
  await expect(modbus.locator('[data-field="reachable"]')).toHaveText('Ja')
  await expect(modbus.locator('[data-field="address"]')).toHaveText('fake:5020 unit 1')
  await expect(page.locator('section[data-source="cloud"] [data-field="reachable"]')).toHaveText('Ja')
  await expect(page.locator('section[data-source="cloud"] details.registers')).toBeHidden()
  const registers = modbus.locator('details.registers')
  await expect(registers.locator('summary')).toHaveText('Register')
  await expect(registers.locator('summary')).toBeVisible()
  await registers.locator('summary').click()
  await expect(registers.locator('tbody[data-table="input"] th')).toHaveText('Input-Register')
  await expect(registers.locator('tbody[data-table="holding"] th')).toHaveText('Holding-Register')
  // pH 7.20, the pH setpoint high 7.50, a register of every page the gateway reads
  await expect(registers.locator('tr[data-register="0x0102"] .value')).toHaveText('720')
  const setpoint = registers.locator('tbody[data-table="holding"] tr[data-register="0x0504"] .value')
  await expect(setpoint).toHaveText('750')
  for (const address of ['0x0000', '0x0206', '0x0280', '0x0300', '0x0322', '0x0408', '0x0427', '0x0434', '0x04e7', '0x04e8', '0x0502', '0x0600']) {
    await expect(registers.locator(`tbody[data-table="holding"] tr[data-register="${address}"]`), address).toHaveCount(1)
  }
  await expect(registers.locator('tbody[data-table="input"] tr[data-register]')).toHaveCount(18)
  await expect(registers.locator('tbody[data-table="holding"] tr[data-register]')).toHaveCount(16 + 20 + 2 + 13 + 4 + 31 + 13 + 8 + 14 + 16 + 12 * 15)
  const notification = live.waitForEvent('framereceived', ({ payload }) => typeof payload === 'string' && JSON.parse(payload).sources === true)
  await fake('modbus/registers', 'POST', { table: 'holding', address: 0x0504, value: 745 })
  await notification
  await expect(setpoint).toHaveText('745')
  await expect(registers).toHaveAttribute('open', '')
})

test('F11 the help of a value explains it, and the help of ORP names the open scaling', async ({ page }) => {
  await overview(page, 'mariadb')
  await tile(page, 'orp').getByRole('button', { name: 'Hilfe zu Redoxpotenzial (ORP)' }).click()
  const help = page.locator('.popover:not([hidden])')
  await expect(help.locator('.help-title')).toHaveText('Redoxpotenzial (ORP)')
  await expect(help.locator('.help-text p')).toHaveCount(2)
  await expect(help.locator('.help-text')).toContainText('Offen ist die Skalierung')
  await help.getByRole('button', { name: 'Schliessen' }).click()
  await expect(help).toHaveCount(0)
  await tile(page, 'temperature').getByRole('button', { name: 'Hilfe zu Wassertemperatur' }).click()
  await page.locator('.popover:not([hidden])').getByRole('link', { name: 'Einstellungen' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Einstellungen' })).toBeVisible()
})

for (const [locale, heading, temperature] of [['fr-CH', 'Aperçu', 'Température de l’eau'], ['it-CH', 'Panoramica', 'Temperatura dell’acqua'], ['en-GB', 'Overview', 'Water temperature']] as const) {
  test(`F10 the browser language ${locale} picks its language, and the selector switches to German and back`, async ({ browser }) => {
    const context = await browser.newContext({ locale })
    const page = await context.newPage()
    await page.goto(base('mariadb'))
    await expect(page.getByRole('heading', { level: 1, name: heading })).toBeVisible()
    await expect(page.locator('html')).toHaveAttribute('lang', locale.slice(0, 2))
    await expect(card(page, 'temperature').locator('.card-title')).toHaveText(temperature)
    await expect(page.locator('body')).not.toContainText('⟦')
    await (await openAccount(page)).locator('#language-menu-select').selectOption('de')
    await expect(page.getByRole('heading', { level: 1, name: 'Übersicht' })).toBeVisible()
    await page.reload()
    await expect(page.getByRole('heading', { level: 1, name: 'Übersicht' })).toBeVisible()
    await (await openAccount(page)).locator('#language-menu-select').selectOption(locale.slice(0, 2))
    await expect(page.getByRole('heading', { level: 1, name: heading })).toBeVisible()
    await context.close()
  })
}

test('F9 without OpenID Connect an expired session shows the reason and continues with a new one', async ({ page }) => {
  await page.goto(`${base('idle')}/system`)
  await expect(page.locator('[data-field="node_uuid"]')).toHaveText('004000344D46500320383432')
  // The variant expires after three idle seconds. Live updates and HTTP fallback on System leave
  // the idle timeout running, and the page reports expiry when the session ends.
  await expect(page.locator('[data-reason="session_expired"]')).toHaveText('Ihre Sitzung ist abgelaufen.', { timeout: 30_000 })
  const answer = await page.request.get(`${base('idle')}/api/current`)
  expect(answer.status()).toBe(401)
  expect((await answer.json()).code).toBe('session_expired')
  await page.getByRole('button', { name: 'Weiter' }).click()
  // the new session draws the page again; it too ends 3s later, so the test ends here
  await expect(page.locator('[data-field="node_uuid"]')).toHaveText('004000344D46500320383432')
})
