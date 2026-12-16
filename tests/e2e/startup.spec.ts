import { expect, test } from '@playwright/test'
import { base } from './stack'

test('VistaPool shows the shared startup during a slow download on a prefixed deep link', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 640 })
  let release!: () => void
  const held = new Promise<void>(resolve => { release = resolve })
  await page.route('**/pkg/frontend_bg.wasm', async route => {
    await held
    await route.continue()
  })
  const startup = page.locator('#startup')
  try {
    await page.goto(`${base('oidc')}/vistapool/system`, { waitUntil: 'commit' })
    const name = startup.getByRole('heading', { name: 'VistaPool' })
    await expect(name).toBeInViewport()
    await expect(name.locator('img')).toHaveJSProperty('src', `${base('oidc')}/vistapool/mrw-pool.png`)
    await expect(startup.getByRole('status')).toHaveText('VistaPool wird geladen …')
    await expect(startup.locator('.startup-track')).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320)
  } finally {
    release()
  }
  await expect(page).toHaveURL(/\/realms\/vistapool\//)
})

test('VistaPool retries a failed frontend download at the original address', async ({ page }) => {
  const address = `${base('live')}/system?probe=1#state`
  await page.route('**/pkg/frontend.js', route => route.abort(), { times: 1 })
  await page.goto(address)
  const startup = page.locator('#startup')
  await expect(startup.getByRole('alert')).toHaveText('VistaPool konnte nicht geladen werden.')
  await startup.getByRole('button', { name: 'Erneut versuchen' }).click()
  await expect(page.getByRole('heading', { name: 'System', exact: true })).toBeVisible()
  await expect(page).toHaveURL(address)
  await expect(startup).toBeHidden()
})

test('VistaPool shows the configured main navigation on its first render', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 })
  await page.routeWebSocket('**/api/live', socket => socket.close())
  let release!: () => void
  const held = new Promise<void>(resolve => { release = resolve })
  await page.route('**/api/current*', async route => {
    await held
    await route.continue()
  })
  try {
    const current = page.waitForRequest(request => new URL(request.url()).pathname === '/api/current')
    await page.goto(base('mariadb'), { waitUntil: 'commit' })
    await current
    await expect(page.locator('#startup').getByRole('status')).toHaveText('VistaPool wird geladen …')
    await expect(page.getByRole('navigation', { name: 'Seiten' })).toHaveCount(0)
  } finally {
    release()
  }
  const nav = page.getByRole('navigation', { name: 'Seiten' })
  await expect(nav.getByRole('link', { name: 'Übersicht', exact: true })).toBeVisible()
  await expect(nav.getByRole('link', { name: 'Steuerung', exact: true })).toBeVisible()
  await expect(page.locator('#startup')).toBeHidden()
})
