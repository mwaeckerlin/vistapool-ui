// The documents describe what the code does: every setting in the README table, every metric in
// the README, every feature with a test, the version in the CHANGELOG, every workaround before
// its review date.
import { readFileSync, readdirSync } from 'node:fs'
import path from 'node:path'
import { webSource } from './web-source.mjs'

// npm and the runner start every script in the project root
const root = process.cwd()
const read = (file) => readFileSync(path.join(root, file), 'utf8')
const problems = []

const settings = read('crates/server/src/settings.rs')
const names = new Set([...settings.matchAll(/\bget\("([A-Z][A-Z0-9_]+)"/g)].map((m) => m[1]))
// the database variables are built from their prefix: MYSQL_PASSWORD from `variable("PASSWORD")`
const database = webSource('database.rs')
for (const prefix of [...database.matchAll(/\("([A-Z]+)", "(?:mysql|postgres)", "([A-Z_]+)"\)/g)]) {
  for (const suffix of [...database.matchAll(/variable\("([A-Z_]+)"\)/g)].map((m) => m[1])) names.add(`${prefix[1]}_${suffix}`)
  names.add(prefix[2])
}
// the operating settings of the settings dialog have their variables in operating.rs
for (const m of read('crates/server/src/operating.rs').matchAll(/Field \{ name: "([A-Z][A-Z0-9_]+)"/g)) names.add(m[1])
if (names.size < 20) problems.push(`only ${names.size} settings found in the app and the shared server crate`)
const readme = read('README.md')
const table = readme.split('\n').filter((line) => line.startsWith('| `'))
for (const name of names) if (!table.some((line) => line.startsWith(`| \`${name}\``))) problems.push(`README configuration table lacks ${name}`)

const metrics = [...read('crates/server/src/metrics.rs').matchAll(/"(vistapool_[a-z_]+)"/g)].map((m) => m[1])
if (metrics.length < 10) problems.push(`only ${metrics.length} metrics found in metrics.rs`)
for (const metric of new Set(metrics)) if (!readme.includes(`\`${metric}`)) problems.push(`README lacks the metric ${metric}`)

const features = read('FEATURES.md')
const numbers = [...features.matchAll(/^#{2,3} (F\d+)\b/gm)].map((m) => m[1])
if (numbers.length < 8) problems.push(`only ${numbers.length} features in FEATURES.md`)
const tests = read('TESTS.md')
for (const f of numbers) if (!tests.includes(`**${f}**`)) problems.push(`TESTS.md has no test for ${f}`)
const specs = readdirSync(path.join(root, 'tests/e2e')).filter((f) => f.endsWith('.spec.ts')).map((f) => read(`tests/e2e/${f}`)).join('\n')
for (const m of specs.matchAll(/test\(`?'?(F\d+)/g)) if (!numbers.includes(m[1])) problems.push(`a test names ${m[1]}, FEATURES.md does not`)

const version = JSON.parse(read('package.json')).version
if (!read('CHANGELOG.md').includes(`**${version}**`)) problems.push(`CHANGELOG.md has no entry for ${version}`)
if (!read('Cargo.toml').includes(`version = "${version}"`)) problems.push(`Cargo.toml does not carry version ${version}`)

const today = new Date().toISOString().slice(0, 10)
for (const m of read('SECURITY-WORKAROUNDS.md').matchAll(/next review (\d{4}-\d{2}-\d{2})/g)) {
  if (m[1] < today) problems.push(`a security workaround passed its review date ${m[1]}`)
}

if (problems.length) {
  console.error(problems.join('\n'))
  process.exit(1)
}
console.log(`docs: ${names.size} settings and ${new Set(metrics).size} metrics documented, ${numbers.length} features with tests, version ${version}`)
