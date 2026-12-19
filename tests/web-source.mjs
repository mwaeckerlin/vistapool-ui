import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import path from 'node:path'

export function webSource(filename) {
  const { packages } = JSON.parse(execFileSync('cargo', ['metadata', '--locked', '--format-version', '1'], {
    encoding: 'utf8', maxBuffer: 32 * 1024 ** 2,
  }))
  const web = packages.find(({ name }) => name === 'mrw-web')
  if (!web) throw new Error('The workspace does not resolve mrw-web.')
  return readFileSync(path.join(path.dirname(web.manifest_path), 'src', filename), 'utf8')
}
