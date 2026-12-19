// Every translation key the frontend uses, and every error code the backend sends, exists in
// every language; the key sets of all files are equal.
import { readFileSync, readdirSync } from 'node:fs'
import path from 'node:path'
import { webSource } from './web-source.mjs'

// npm and the runner start every script in the project root
const root = process.cwd()
const read = (file) => readFileSync(path.join(root, file), 'utf8')
const de = JSON.parse(read('crates/i18n/de.json'))
const languages = Object.fromEntries(['de', 'fr', 'it', 'en'].map((code) => [code, JSON.parse(read(`crates/i18n/${code}.json`))]))
const problems = []

for (const [code, table] of Object.entries(languages)) {
  for (const key of Object.keys(de)) if (!(key in table)) problems.push(`missing in ${code}: ${key}`)
  for (const key of Object.keys(table)) if (!(key in de)) problems.push(`only in ${code}: ${key}`)
}

const frontend = readdirSync(path.join(root, 'crates/frontend/src')).map((f) => read(`crates/frontend/src/${f}`)).join('\n')
const used = new Set([...frontend.matchAll(/"([a-z][a-z_]*\.[a-z_]+)"/g)].map((m) => m[1]))
for (const key of used) if (!(key in de)) problems.push(`used by the frontend, missing: ${key}`)

const backend = ['crates/server/src/error.rs', 'crates/server/src/app.rs', 'crates/server/src/control.rs'].map(read).join('\n')
const codes = new Set([...backend.matchAll(/(?:StatusCode::[A-Z_]+|gateway),\s*"([a-z_]+)"/g)].map((m) => m[1]))
for (const m of backend.matchAll(/Refusal::[A-Za-z]+ => "(setting_[a-z_]+)"/g)) codes.add(m[1])
for (const m of backend.matchAll(/forbidden\("([a-z_]+)"/g)) codes.add(m[1])
// the codes of a failed optional source, one beside each code of the controller
for (const m of backend.matchAll(/\("device_[a-z_]+", "(source_[a-z_]+)"\)/g)) codes.add(m[1])
if (codes.size < 15) problems.push(`only ${codes.size} error codes found in the backend`)
for (const code of [...codes, 'offline', 'service_unreachable']) if (!(`error.${code}` in de)) problems.push(`error code without text: ${code}`)
const signIn = [...webSource('oidc.rs').matchAll(/=> "(oidc_[a-z_]+)"/g)].map((m) => m[1])
if (signIn.length < 5) problems.push(`only ${signIn.length} sign-in codes found in the shared server crate`)
for (const code of ['no_session', 'session_expired', ...signIn]) if (!(`reason.${code}` in de)) problems.push(`login reason without text: ${code}`)
// every value, every operating setting and its help, every source
for (const kind of ['temperature', 'ph', 'orp', 'chlorine', 'conductivity']) {
  for (const key of [`reading.${kind}`, `help.reading.${kind}`]) if (!(key in de)) problems.push(`value without text: ${key}`)
}
for (const m of read('crates/server/src/operating.rs').matchAll(/Field \{ name: "([A-Z][A-Z0-9_]+)"/g)) {
  for (const key of [`operating.${m[1]}`, `help.operating.${m[1]}`]) if (!(key in de)) problems.push(`setting without text: ${key}`)
}
for (const m of read('crates/server/src/source.rs').matchAll(/fn kind\(&self\) -> &'static str \{\s*"([a-z_]+)"/g)) if (!(`source.${m[1]}` in de)) problems.push(`source without text: ${m[1]}`)
// every point and mode of the optional sources, and the reason of every refused value
const points = read('crates/readings/src/points.rs')
for (const m of points.matchAll(/(?:number|switch|time)\("([a-z0-9_]+)"|key: "([a-z0-9_]+)"/g)) if (!(`point.${m[1] ?? m[2]}` in de)) problems.push(`point without text: ${m[1] ?? m[2]}`)
for (const m of points.matchAll(/\(\d+, "([a-z]+)"\)/g)) if (!(`mode.${m[1]}` in de)) problems.push(`mode without text: ${m[1]}`)
for (const key of ['source.modbus', 'source.cloud', 'system.source_off']) if (!(key in de)) problems.push(`source without text: ${key}`)
for (const reason of ['read_only', 'wrong_type', 'below_minimum', 'above_maximum', 'not_a_mode', 'not_a_time']) if (!(`refusal.${reason}` in de)) problems.push(`refusal without text: ${reason}`)
for (const [code, table] of Object.entries(languages)) {
  for (const [key, value] of Object.entries(table)) if (value.includes('ß')) problems.push(`ß in ${code} ${key}`)
}

if (problems.length) {
  console.error(problems.join('\n'))
  process.exit(1)
}
console.log(`i18n: ${Object.keys(de).length} keys in ${Object.keys(languages).length} languages, ${used.size} used by the frontend, ${codes.size} backend error codes`)
