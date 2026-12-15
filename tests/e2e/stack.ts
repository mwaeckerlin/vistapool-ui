import { readFileSync } from 'node:fs'
import { expect, type Locator, type Page } from '@playwright/test'

type Stack = { ports: Record<string, number>, password: string, metricsToken: string }

// the run that started the compose stack names its state file and itself (tests/stack.mjs)
function stack (): Stack {
  const file = process.env.TEST_STACK_STATE
  const run = process.env.TEST_RUN
  if (!file || !run) throw new Error('TEST_STACK_STATE and TEST_RUN are not set: the browser tests run through npm test')
  const state = JSON.parse(readFileSync(file, 'utf8'))
  if (state.run !== run) throw new Error(`${file} belongs to run ${state.run}, not to run ${run}`)
  return state
}

export type Variant = 'postgres' | 'mariadb' | 'mysql' | 'history' | 'live' | 'idle' | 'down' | 'oidc' | 'cloud'

export const base = (variant: Variant): string => `http://127.0.0.1:${stack().ports[variant]}`
export const password = (): string => stack().password
export const metricsAddress = (): string => `http://127.0.0.1:${stack().ports.metrics}/metrics`
export const metricsToken = (): string => stack().metricsToken

/** The controller every variant reads, or the one only the variant `history` reads. */
export type Fake = 'fake' | 'fakeHistory'

const control = (path: string, which: Fake): string => `http://127.0.0.1:${stack().ports[which]}/_fake/${path}`

export async function fake (path: string, method = 'GET', body?: unknown, which: Fake = 'fake'): Promise<any> {
  const response = await fetch(control(path, which), {
    method,
    headers: body === undefined ? {} : { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body)
  })
  if (!response.ok) throw new Error(`fake ${method} ${path}: ${response.status}`)
  const text = await response.text()
  return text ? JSON.parse(text) : null
}

export type Received = { method: string, path: string, status: number }

export const reset = async (which: Fake = 'fake'): Promise<void> => { await fake('reset', 'POST', undefined, which) }
export const requests = async (): Promise<Received[]> => fake('requests')
/** Sets the cell of a row of the status page, as the page writes it. */
export const setRow = async (label: string, value: string, which: Fake = 'fake'): Promise<void> => { await fake('values', 'POST', { label, value }, which) }

/** Waits until the service of a variant has read the controller after `since` (seconds), through
 * its own API: the session the page opens, then the time of its last successful read. A read that
 * started later reads the page as the fake serves it since then; the service reads every 2s. */
export async function freshRead (page: Page, variant: Variant, since: number): Promise<void> {
  await page.request.get(`${base(variant)}/api/session`)
  await expect(async () => {
    const current = await (await page.request.get(`${base(variant)}/api/current`)).json()
    expect(current.read_at ?? 0).toBeGreaterThan(since)
  }).toPass({ timeout: 30_000, intervals: [1_000] })
}
export const removeRow = async (label: string): Promise<void> => { await fake('values', 'POST', { label, remove: true }) }
export const setMode = async (mode: Record<string, unknown>): Promise<void> => { await fake('mode', 'POST', mode) }

/** Opens the overview of a variant without sign-in and waits until the values of a read stand in the cards. */
export async function overview (page: Page, variant: Variant): Promise<void> {
  await page.goto(base(variant))
  await expect(page.getByRole('heading', { level: 1, name: 'Übersicht' })).toBeVisible()
  await expect(page.locator('.reading-card').first()).toBeVisible()
  await expect(page.locator('.reading-card[data-state="loading"]')).toHaveCount(0)
}

/** A card of the board of the overview, by its key: `temperature`, `chart:ph`. */
export const card = (page: Page, key: string) => page.locator(`.dashboard-card[data-card="${key}"]`)

/** The body of the card of the current value of a reading, with its state. */
export const tile = (page: Page, reading: string) => page.locator(`.reading-card[data-reading="${reading}"]`)

/** The chart of the card of a reading's history. */
export const chart = (page: Page, reading: string) => card(page, `chart:${reading}`).locator('figure.chart')

/** Opens the menu of a card and shows the table of its chart. */
export async function chartTable (page: Page, key: string): Promise<Locator> {
  const options = card(page, key).locator('.chart-options')
  await card(page, key).locator('button.chart-menu-button').click()
  await options.locator('[data-chart-table]').click()
  return options.locator('[data-chart-table-content] table')
}

/** Opens the account menu of the header: the language, the level, the settings and the sign-out. */
export async function openAccount (page: Page): Promise<Locator> {
  const button = page.locator('header.top .account-button')
  if ((await button.getAttribute('aria-expanded')) !== 'true') await button.click()
  return page.locator('.account-panel')
}

/** The tab or menu entry of a page; a narrow window opens its menu first. */
export async function openMenu (page: Page): Promise<void> {
  const button = page.locator('header.top .menu-button')
  if (await button.isVisible() && (await button.getAttribute('aria-expanded')) !== 'true') await button.click()
}

/** The CSRF token of the session the page holds at the service below `service`. */
export async function csrf (page: Page, service: string): Promise<string> {
  return (await (await page.request.get(`${service}/api/session`)).json()).csrf
}
