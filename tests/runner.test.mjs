// The inventory of the runner: every case has one stable ID, its prerequisites exist, and every
// browser test runs in Chromium and in Firefox.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'

// the runner starts its tests in the project root
const root = process.cwd()

test('the runner lists every case once, with known prerequisites and both browsers', () => {
  const listed = spawnSync('node', ['tests/run.mjs', '--list'], { cwd: root, encoding: 'utf8', maxBuffer: 16 * 1024 * 1024 })
  assert.equal(listed.status, 0, listed.stderr)
  const rows = listed.stdout.split('\n').filter((l) => l.trim()).map((line) => {
    const match = line.match(/^\s*\d+ (passed |pending) (.*?)(?: {2}\(needs (.*)\))?$/)
    assert.ok(match, `a row of the inventory: ${line}`)
    return { id: match[2], needs: match[3] ? match[3].split(', ') : [] }
  })
  const ids = rows.map((r) => r.id)
  assert.equal(new Set(ids).size, ids.length, 'every ID once')
  for (const id of ['docs', 'runner', 'i18n', 'compose', 'audit:npm', 'audit:cargo', 'rust:unit', 'image:build', 'image:contract', 'store:postgres', 'store:mariadb', 'store:mysql']) {
    assert.ok(ids.includes(id), `${id} is in the inventory`)
  }
  for (const row of rows) for (const need of row.needs) assert.ok(ids.includes(need), `${row.id} needs ${need}, which exists`)
  const browsers = ids.filter((id) => id.startsWith('e2e:'))
  assert.ok(browsers.length > 0, 'the inventory holds browser tests')
  for (const id of browsers.filter((id) => id.startsWith('e2e:chromium:'))) {
    assert.ok(browsers.includes(id.replace('e2e:chromium:', 'e2e:firefox:')), `${id} runs in Firefox too`)
  }
  assert.equal(browsers.filter((id) => id.startsWith('e2e:firefox:')).length, browsers.length / 2, 'as many Firefox as Chromium cases')
})
