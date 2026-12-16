import { test, expect, type Page } from '@playwright/test'
import { base, csrf, openAccount, password, reset, tile } from './stack'

test.beforeEach(async () => { await reset() })

// Keycloak renders its login form after its start; the bound covers a cold start.
const signIn = 60_000

const app = (): string => `${base('oidc')}/vistapool/`
const signInRequested = (page: Page) => page.waitForRequest(`${app()}auth/login`, { timeout: signIn })

/** Signs in at Keycloak on the form it shows. */
async function keycloak (page: Page, user: string): Promise<void> {
  const name = page.locator('input[name="username"]')
  try {
    await name.waitFor({ state: 'visible', timeout: signIn })
  } catch (error) {
    const text = (await page.locator('body').innerText().catch(() => '')).slice(0, 500)
    throw new Error(`the login form of Keycloak did not appear at ${page.url()}: ${text}\n${String(error)}`)
  }
  await name.fill(user)
  await page.locator('input[name="password"]').fill(password())
  await page.locator('#kc-login').click()
}

async function signedIn (page: Page, user: string): Promise<void> {
  await page.goto(app())
  await keycloak(page, user)
  await expect(page.getByRole('heading', { level: 1, name: 'Übersicht' })).toBeVisible({ timeout: signIn })
  await expect(tile(page, 'ph').locator('.value')).toBeVisible()
}

test('F9 without a session VistaPool opens the identity provider directly', async ({ page }) => {
  const handoff = signInRequested(page)
  await page.goto(app())
  await handoff
  await expect(page.locator('input[name="username"]')).toBeVisible({ timeout: signIn })
  await expect(page).toHaveURL(/\/realms\/vistapool\/protocol\/openid-connect\/auth/)
  await expect(page.locator('main.login')).toHaveCount(0)
  for (const path of ['api/current', 'api/history?series=ph&from=0&to=1', 'api/changes', 'api/operating', 'api/problems', 'api/system']) {
    expect((await page.request.get(`${app()}${path}`)).status(), path).toBe(401)
  }
})

test('F9 a member of the group Home signs in below the base path and sees the values', async ({ page }) => {
  await signedIn(page, 'home-user')
  await expect(page.locator('header.top .account-button .label')).toHaveText('home-user')
  expect(new URL(page.url()).pathname).toBe('/vistapool/')
  const sid = (await page.context().cookies()).find((c) => c.name === 'sid')
  expect([sid?.path, sid?.secure, sid?.httpOnly, sid?.sameSite]).toEqual(['/vistapool/', false, true, 'Strict'])
  await expect(tile(page, 'ph').locator('.value')).toHaveText('7.00')
  await expect((await openAccount(page)).getByRole('link', { name: 'System' })).toHaveAttribute('href', '/vistapool/system')
})

test('F9 the service refuses a user outside the group Home', async ({ page }) => {
  await page.goto(app())
  await keycloak(page, 'guest-user')
  await expect(page.locator('[data-reason="oidc_group"]')).toContainText('gehört nicht zur Gruppe', { timeout: signIn })
  expect((await page.context().cookies()).find((c) => c.name === 'sid')).toBeUndefined()
})

test('F9 an existing provider session opens the original VistaPool address', async ({ page }) => {
  await signedIn(page, 'home-user')
  await page.context().clearCookies({ name: 'sid' })
  expect((await page.request.get(`${app()}api/session`)).status()).toBe(401)
  const destination = `${app()}system?view=details#main`
  await page.evaluate(address => {
    sessionStorage.setItem('vistapool-ui.oidc.signed-out:/vistapool/', '1')
    sessionStorage.setItem('vistapool-ui.oidc.destination:/vistapool/', address)
  }, app())
  const handoff = signInRequested(page)
  await page.goto(destination)
  await handoff
  await expect(page.locator('header.top .account-button .label')).toHaveText('home-user', { timeout: signIn })
  await expect(page).toHaveURL(destination)
  await expect(page.locator('main.login')).toHaveCount(0)
})

test('F9 a tampered state is refused', async ({ page }) => {
  const start = await page.request.get(`${app()}auth/login`, { maxRedirects: 0 })
  expect(start.status()).toBe(303)
  const authorize = new URL(start.headers().location)
  authorize.searchParams.set('state', `${authorize.searchParams.get('state')}x`)
  await page.goto(authorize.toString())
  await keycloak(page, 'home-user')
  await expect(page.locator('[data-reason="oidc_state"]')).toContainText('nicht in diesem Browser begonnen', { timeout: signIn })
})

test('F6 F7 F9 only OIDC_ADMIN_GROUP changes the settings, and the change log names the user', async ({ page }) => {
  await signedIn(page, 'home-user')
  await page.goto(`${app()}settings`)
  await expect(page.locator('[data-reason="forbidden"]')).toContainText('OIDC_ADMIN_GROUP')
  await expect(page.locator('form[data-setting="RECORDER_INTERVAL"] input')).toBeDisabled()
  await expect(page.getByRole('button', { name: 'Speichern', exact: true })).toHaveCount(0)
  const answer = await page.request.post(`${app()}api/operating`, { headers: { 'x-csrf-token': await csrf(page, app().replace(/\/$/, '')) }, data: { name: 'RECORDER_INTERVAL', value: '5s' } })
  expect((await answer.json()).code).toBe('settings_forbidden')
  await page.context().clearCookies()
  await signedIn(page, 'admin-user')
  await page.goto(`${app()}settings`)
  const keepalive = page.locator('form[data-setting="RECORDER_KEEPALIVE"]')
  await keepalive.locator('input').fill('30m')
  await keepalive.getByRole('button', { name: 'Speichern', exact: true }).click()
  await expect(keepalive.locator('[data-field="source"]')).toHaveText('in den Einstellungen gespeichert')
  await page.goto(`${app()}changes`)
  await expect(page.locator('table.changes tbody tr').first().locator('.user')).toHaveText('admin-user')
  await page.goto(`${app()}settings`)
  await page.locator('form[data-setting="RECORDER_KEEPALIVE"]').getByRole('button', { name: 'Vorgabe verwenden' }).click()
  await expect(page.locator('form[data-setting="RECORDER_KEEPALIVE"] [data-field="source"]')).toHaveText('Vorgabe')
})

test('F9 logout starts SSO and an active provider session returns to the dashboard', async ({ page }) => {
  await signedIn(page, 'home-user')
  const previous = await csrf(page, app().replace(/\/$/, ''))
  await page.goto(`${app()}system`)
  const handoff = signInRequested(page)
  await (await openAccount(page)).getByRole('button', { name: 'Abmelden' }).click()
  await handoff
  await expect(page).toHaveURL(app(), { timeout: signIn })
  await expect(page.getByRole('heading', { level: 1, name: 'Übersicht' })).toBeVisible()
  await expect(page.locator('main.login')).toHaveCount(0)
  expect(await csrf(page, app().replace(/\/$/, ''))).not.toBe(previous)
})

test('F9 logout without a provider session opens Keycloak directly', async ({ page }) => {
  await signedIn(page, 'home-user')
  await page.context().clearCookies({ name: /^(?!sid$).+$/ })
  const handoff = signInRequested(page)
  await (await openAccount(page)).getByRole('button', { name: 'Abmelden' }).click()
  await handoff
  await expect(page).toHaveURL(/\/realms\/vistapool\/protocol\/openid-connect\/auth/)
  await expect(page.locator('input[name="username"]')).toBeVisible({ timeout: signIn })
  await expect(page.locator('main.login')).toHaveCount(0)
  expect((await page.request.get(`${app()}api/session`)).status()).toBe(401)
})
