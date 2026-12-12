import { test, expect, type Page } from '@playwright/test'
import { base, csrf, reset } from './stack'

test.beforeEach(async () => { await reset() })

/** The settings page of a variant, with its fields drawn. */
async function settings (page: Page, variant: 'mariadb' | 'postgres' | 'mysql'): Promise<void> {
  await page.goto(`${base(variant)}/system`)
  await page.getByRole('link', { name: 'Einstellungen öffnen' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Einstellungen' })).toBeVisible()
}

const GROUPS = [
  ['Messung', ['RECORDER_INTERVAL', 'RECORDER_KEEPALIVE']],
  ['Aufbewahrung', ['RECORDER_RAW_RETENTION', 'RECORDER_AGGREGATE_RETENTION', 'CHANGES_RETENTION']],
  ['Diagramme', ['HISTORY_MAX_POINTS']],
  ['Poolsteuerung', ['VISTAPOOL_TIMEOUT']],
  ['Sitzungen', ['SESSION_IDLE_TIMEOUT', 'SESSION_MAX_AGE']]
] as const

test('F6 the settings stand in their groups, each with its source, its button and its help', async ({ page }) => {
  await settings(page, 'postgres')
  const headings = await page.locator('.operating-group h2').allTextContents()
  expect(headings).toEqual(GROUPS.map(([heading]) => heading))
  for (const [heading, names] of GROUPS) {
    const group = page.locator('.operating-group').filter({ has: page.getByRole('heading', { name: heading }) })
    expect(await group.locator('form').evaluateAll((forms) => forms.map((f) => f.getAttribute('data-setting')))).toEqual([...names])
  }
  const interval = page.locator('form[data-setting="RECORDER_INTERVAL"]')
  await expect(interval.locator('[data-field="source"]')).toHaveText('aus der Umgebungsvariable')
  await expect(interval.locator('input')).toHaveValue('2s')
  await expect(interval.getByRole('button', { name: 'Speichern', exact: true })).toBeDisabled()
  await expect(page.locator('form[data-setting="CHANGES_RETENTION"] input')).toHaveAttribute('placeholder', 'unbefristet')
  await interval.getByRole('button', { name: 'Hilfe zu Messintervall' }).click()
  const help = page.locator('.popover:not([hidden])')
  await expect(help.locator('.help-title')).toHaveText('Messintervall')
  await expect(help.locator('.help-text')).toContainText('von 1s bis 1d. Vorgabe: 60s.')
  await page.keyboard.press('Escape')
  await expect(help).toHaveCount(0)
})

test('F6 F7 a saved value applies, enters the change log without a user and returns to the variable', async ({ page }) => {
  await settings(page, 'postgres')
  const keepalive = page.locator('form[data-setting="RECORDER_KEEPALIVE"]')
  await keepalive.locator('input').fill('20m')
  await keepalive.getByRole('button', { name: 'Speichern', exact: true }).click()
  await expect(keepalive.locator('[data-field="source"]')).toHaveText('in den Einstellungen gespeichert')
  await expect(keepalive).toContainText('Vorgabe: 15m')
  await page.getByRole('link', { name: 'Änderungen der Einstellungen' }).click()
  const entry = page.locator('table.changes tbody tr').first()
  await expect(entry).toHaveAttribute('data-setting', 'RECORDER_KEEPALIVE')
  await expect(entry.locator('.change')).toHaveText('15m → 20m')
  await expect(entry.locator('.user')).toHaveText('ohne Anmeldung')
  // the filter offers the settings the log holds, and narrows the list to one
  await page.locator('select[name="setting"]').selectOption('RECORDER_KEEPALIVE')
  await expect(page.locator('table.changes tbody tr[data-setting]:not([data-setting="RECORDER_KEEPALIVE"])')).toHaveCount(0)
  await settings(page, 'postgres')
  await page.locator('form[data-setting="RECORDER_KEEPALIVE"]').getByRole('button', { name: 'Vorgabe verwenden' }).click()
  await expect(page.locator('form[data-setting="RECORDER_KEEPALIVE"] [data-field="source"]')).toHaveText('Vorgabe')
})

test('F6 a value outside its bounds is refused with its reason and changes nothing', async ({ page }) => {
  await settings(page, 'postgres')
  const timeout = page.locator('form[data-setting="VISTAPOOL_TIMEOUT"]')
  for (const [value, text] of [['10m', 'Maximum 5m'], ['soon', 'keine Dauer']]) {
    await timeout.locator('input').fill(value)
    await timeout.getByRole('button', { name: 'Speichern', exact: true }).click()
    await expect(timeout.locator('.message.error')).toContainText(text)
  }
  await page.reload()
  await expect(page.locator('form[data-setting="VISTAPOOL_TIMEOUT"] [data-field="source"]')).toHaveText('aus der Umgebungsvariable')
  // the service refuses a change without the token of the session
  const refused = await page.request.post(`${base('postgres')}/api/operating`, { data: { name: 'VISTAPOOL_TIMEOUT', value: '5s' } })
  expect(refused.status()).toBe(403)
  const accepted = await page.request.post(`${base('postgres')}/api/operating`, { headers: { 'x-csrf-token': await csrf(page, base('postgres')) }, data: { name: 'VISTAPOOL_TIMEOUT', value: null } })
  expect(accepted.status()).toBe(200)
})

test('F6 with SETTINGS_DIALOG off only the variables apply', async ({ page }) => {
  await page.goto(`${base('mysql')}/system`)
  await expect(page.locator('[data-operating="off"]')).toHaveAttribute('data-reason', 'dialog_off')
  await page.goto(`${base('mysql')}/settings`)
  await expect(page.locator('.operating[data-operating="off"] form')).toHaveCount(0)
  const answer = await page.request.post(`${base('mysql')}/api/operating`, { headers: { 'x-csrf-token': await csrf(page, base('mysql')) }, data: { name: 'RECORDER_INTERVAL', value: '5s' } })
  expect((await answer.json()).code).toBe('settings_dialog_off')
})

test('F6 F7 without a database the settings and the change log say why they are off', async ({ page }) => {
  await page.goto(`${base('live')}/settings`)
  await expect(page.locator('p[data-operating="off"]')).toHaveAttribute('data-reason', 'no_database')
  await page.goto(`${base('live')}/changes`)
  await expect(page.locator('[data-changes="inactive"]')).toHaveText('Änderungen werden nur mit einer Datenbank aufgezeichnet, und keine ist eingerichtet.')
})
