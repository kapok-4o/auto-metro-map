import { execFileSync } from 'node:child_process'
import { copyFileSync } from 'node:fs'

const root = new URL('../../', import.meta.url)
const target = 'wasm32-unknown-unknown'
execFileSync('cargo', [
  'build', '--locked', '--release', '--target', target, '-p', 'auto-metro-map-wasm',
  // Panic locations in the published module must not contain local dependency paths.
  '--config', 'profile.release.trim-paths="all"',
], {
  cwd: root,
  stdio: 'inherit',
})
copyFileSync(
  new URL(`target/${target}/release/auto_metro_map_wasm.wasm`, root),
  new URL('../src/metro.wasm', import.meta.url),
)
