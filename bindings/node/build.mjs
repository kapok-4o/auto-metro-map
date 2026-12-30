import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync } from 'node:fs'

const root = new URL('../../', import.meta.url)
const dist = new URL('./dist/', import.meta.url)
const target = 'wasm32-unknown-unknown'

execFileSync('cargo', [
  'build', '--locked', '--offline', '--release', '--target', target, '-p', 'auto-metro-map-wasm',
  // Keep local dependency paths out of panic locations in the packaged Wasm.
  '--config', 'profile.release.trim-paths="all"',
], { cwd: root, stdio: 'inherit' })

mkdirSync(dist, { recursive: true })
copyFileSync(new URL(`target/${target}/release/auto_metro_map_wasm.wasm`, root), new URL('metro.wasm', dist))
copyFileSync(new URL('LICENSE', root), new URL('LICENSE', dist))
