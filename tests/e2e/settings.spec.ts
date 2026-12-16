import { test, expect, type Page } from '@playwright/test'
import { base, csrf, openAccount, reset } from './stack'

test.beforeEach(async () => { await reset() })

/** The settings page of a variant, with its fields drawn. */
async function settings (page: Page, variant: 'mariadb' | 'postgres' | 'mysql'): Promise<void> {
  await page.goto(`${base(variant)}/system`)
  await (await openAccount(page)).getByRole('link', { name: 'Einstellungen', exact: true }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Einstellungen' })).toBeVisible()
}

const GROUPS = [
  ['Messung', ['RECORDER_INTERVAL', 'RECORDER_KEEPALIVE']],
  ['Aufbewahrung', ['RECORDER_RAW_RETENTION', 'RECORDER_AGGREGATE_RETENTION', 'CHANGES_RETENTION']],
  ['Diagramme', ['HISTORY_MAX_POINTS']],
  ['Poolsteuerung', ['VISTAPOOL_TIMEOUT']],
  ['Sitzungen', ['SESSION_IDLE_TIMEOUT', 'SESSION_MAX_AGE']]
] as const

test('F6 the settings stand in their groups, each with its source and its help', async ({ page }) => {
  await settings(page, 'postgres')
  await expect(page.locator('.operating-group h2')).toHaveText(GROUPS.map(([heading]) => heading))
  for (const [heading, names] of GROUPS) {
    const group = page.locator('.operating-group').filter({ has: page.getByRole('heading', { name: heading }) })
    expect(await group.locator('.operating-field').evaluateAll((fields) => fields.map(field => field.getAttribute('data-setting')))).toEqual([...names])
  }
  const interval = page.locator('.operating-field[data-setting="RECORDER_INTERVAL"]')
  await expect(interval.locator('[data-field="source"]')).toHaveText('aus der Umgebungsvariable')
  await expect(interval.locator('input')).toHaveValue('2s')
  await expect(interval.locator('input')).toBeEditable()
  await expect(page.locator('.operating-field[data-setting="CHANGES_RETENTION"] input')).toHaveAttribute('placeholder', 'unbefristet')
  await interval.getByRole('button', { name: 'Hilfe zu Messintervall' }).click()
  const help = page.locator('.popover:not([hidden])')
  await expect(help.locator('.help-title')).toHaveText('Messintervall')
  await expect(help.locator('.help-text')).toContainText('von 1s bis 1d. Vorgabe: 60s.')
  await page.keyboard.press('Escape')
  await expect(help).toHaveCount(0)
})

test('F6 F7 a saved value applies, enters the change log without a user and returns to the variable', async ({ page }) => {
  await settings(page, 'postgres')
  const keepalive = page.locator('.operating-field[data-setting="RECORDER_KEEPALIVE"]')
  await keepalive.locator('input').fill('20m')
  await keepalive.locator('input').press('Enter')
  await expect(keepalive.locator('[data-field="source"]')).toHaveText('in den Einstellungen gespeichert')
  await expect(keepalive).toContainText('Vorgabe: 15m')
  await (await openAccount(page)).getByRole('link', { name: 'Änderungen', exact: true }).click()
  const entry = page.locator('table.changes tbody tr').first()
  await expect(entry).toHaveAttribute('data-setting', 'RECORDER_KEEPALIVE')
  await expect(entry.locator('.change')).toHaveText('15m → 20m')
  await expect(entry.locator('.user')).toHaveText('ohne Anmeldung')
  // the filter offers the settings the log holds, and narrows the list to one
  await page.locator('select[name="setting"]').selectOption('RECORDER_KEEPALIVE')
  await expect(page.locator('table.changes tbody tr[data-setting]:not([data-setting="RECORDER_KEEPALIVE"])')).toHaveCount(0)
  await settings(page, 'postgres')
  await keepalive.getByRole('button', { name: 'Vorgabe verwenden' }).click()
  await expect(keepalive.locator('[data-field="source"]')).toHaveText('Vorgabe')
})

test('F6 a value outside its bounds is refused with its reason and changes nothing', async ({ page }) => {
  await settings(page, 'postgres')
  const timeout = page.locator('.operating-field[data-setting="VISTAPOOL_TIMEOUT"]')
  for (const [value, text] of [['10m', 'Maximum 5m'], ['soon', 'keine Dauer']]) {
    await timeout.locator('input').fill(value)
    await timeout.locator('input').blur()
    await expect(timeout.locator('.message.error')).toContainText(text)
  }
  await page.reload()
  await expect(timeout.locator('[data-field="source"]')).toHaveText('aus der Umgebungsvariable')
  // the service refuses a change without the token of the session
  const refused = await page.request.post(`${base('postgres')}/api/operating`, { data: { name: 'VISTAPOOL_TIMEOUT', value: '5s' } })
  expect(refused.status()).toBe(403)
  const accepted = await page.request.post(`${base('postgres')}/api/operating`, { headers: { 'x-csrf-token': await csrf(page, base('postgres')) }, data: { name: 'VISTAPOOL_TIMEOUT', value: null } })
  expect(accepted.status()).toBe(200)
})

test('F6 edits made while a setting saves are applied in order and survive reload', async ({ page }) => {
  await settings(page, 'postgres')
  const root = base('postgres')
  const endpoint = `${root}/api/operating`
  const keepalive = page.locator('.operating-field[data-setting="RECORDER_KEEPALIVE"] input')
  const timeout = page.locator('.operating-field[data-setting="VISTAPOOL_TIMEOUT"] input')
  const { fields } = await (await page.request.get(endpoint)).json()
  const originals = fields.filter((field: { name: string }) => ['RECORDER_KEEPALIVE', 'VISTAPOOL_TIMEOUT'].includes(field.name))
  const writes: Array<{ name: string, value: string }> = []
  let acknowledge!: () => void
  const written = new Promise<void>(resolve => { acknowledge = resolve })
  let release!: () => void
  const released = new Promise<void>(resolve => { release = resolve })
  await page.route(endpoint, async route => {
    if (route.request().method() !== 'POST') {
      await route.continue()
      return
    }
    writes.push(route.request().postDataJSON())
    if (writes.length === 1) {
      // Hold the real accepted response while the user edits this field and a second one.
      const response = await route.fetch()
      acknowledge()
      await released
      await route.fulfill({ response })
    } else {
      await route.continue()
    }
  })
  try {
    await keepalive.fill('20m')
    await keepalive.press('Enter')
    await written
    await keepalive.fill('25m')
    await timeout.fill('6s')
    await timeout.press('Enter')
    expect(writes).toEqual([{ name: 'RECORDER_KEEPALIVE', value: '20m' }])
    release()
    await expect(page.locator('.form-state')).toHaveText('Gespeichert.')
    expect(writes).toEqual([
      { name: 'RECORDER_KEEPALIVE', value: '20m' },
      { name: 'RECORDER_KEEPALIVE', value: '25m' },
      { name: 'VISTAPOOL_TIMEOUT', value: '6s' }
    ])
    await page.reload()
    await expect(keepalive).toHaveValue('25m')
    await expect(timeout).toHaveValue('6s')
  } finally {
    release()
    await page.unroute(endpoint)
    const token = await csrf(page, root)
    for (const field of originals) {
      const response = await page.request.post(endpoint, {
        headers: { 'x-csrf-token': token },
        data: { name: field.name, value: field.source === 'dialog' ? field.value : null }
      })
      expect(response.status()).toBe(200)
    }
  }
})

test('F6 with SETTINGS_DIALOG off only the variables apply', async ({ page }) => {
  await settings(page, 'mysql')
  await expect(page.locator('p[data-operating="off"]')).toHaveAttribute('data-reason', 'dialog_off')
  await expect(page.locator('.operating-field')).toHaveCount(0)
  const answer = await page.request.post(`${base('mysql')}/api/operating`, { headers: { 'x-csrf-token': await csrf(page, base('mysql')) }, data: { name: 'RECORDER_INTERVAL', value: '5s' } })
  expect((await answer.json()).code).toBe('settings_dialog_off')
})

test('F6 F7 without a database the settings and the change log say why they are off', async ({ page }) => {
  await page.goto(`${base('live')}/settings`)
  await expect(page.locator('p[data-operating="off"]')).toHaveAttribute('data-reason', 'no_database')
  await page.goto(`${base('live')}/changes`)
  await expect(page.locator('[data-changes="inactive"]')).toHaveText('Änderungen werden nur mit einer Datenbank aufgezeichnet, und keine ist eingerichtet.')
})
