// Run from the project root. One map per line on stdout, quality reports on stderr.
import { execFileSync } from 'node:child_process'
import { dirname } from 'node:path'
import { mkdirSync } from 'node:fs'

const build = execFileSync('cargo', [
  'build', '--quiet', '-p', 'auto-metro-map', '--message-format=json',
], { encoding: 'utf8' })

// Use the artifacts from this build even if other profiles or versions are cached.
const libraries = new Map<string, string>()
for (const line of build.trim().split('\n')) {
  const item = JSON.parse(line)
  if (item.reason !== 'compiler-artifact') continue
  const lib = item.filenames.find((file: string) => file.endsWith('.rlib'))
  if (lib) libraries.set(item.target.name, lib)
}

const json = libraries.get('serde_json')
const core = libraries.get('auto_metro_map')
if (!core || !json) throw new Error('Missing layout libraries')
const out = 'web/src/morph/dist'
mkdirSync(out, { recursive: true })
execFileSync('rustc', [
  '--edition=2021', 'web/src/morph/tests/layout.rs',
  '--extern', 'auto_metro_map=' + core, '--extern', 'serde_json=' + json,
  '-L', 'dependency=' + dirname(json), '-o', out + '/layout',
])
execFileSync(out + '/layout', process.argv.slice(2), { stdio: 'inherit' })
