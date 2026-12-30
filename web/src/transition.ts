import { createMorph } from './morph/index.ts'
import type { Frame } from './morph/index.ts'
import type { Result } from './engine.ts'
import { bounds, fit, projection, reframe } from './view.ts'
import type { Box } from './view.ts'

export function advance(from: number, target: number, elapsed: number, reduced: boolean) {
  if (reduced) return target
  const step = elapsed / 850
  return from < target ? Math.min(target, from + step) : Math.max(target, from - step)
}

// The camera moves only while the names are hidden. Both end frames use
// the renderer's own framing, including its legend and terminal badges.
export function camera(a: Box, b: Box, progress: number): Box {
  const t = Math.min(1, Math.max(0, (progress - 0.14) / 0.72))
  const w = t * t * (3 - 2 * t)
  const mix = (x: number, y: number) => x + w * (y - x)
  const from = reframe(a, b)
  return { ...b, x: mix(from.x, b.x), y: mix(from.y, b.y), width: mix(from.width, b.width), height: mix(from.height, b.height) }
}

// Use a canvas only during movement. Rebuilding the complete SVG, including
// label and badge placement, on every frame would block touch gestures.
function paint(ctx: CanvasRenderingContext2D, frame: Frame, box: Box, colors: string[], paper: string) {
  const { width, height } = ctx.canvas
  const { x, y, scale, origin: [ox, oy] } = projection(box, width, height, fit)
  ctx.resetTransform()
  ctx.fillStyle = paper
  ctx.fillRect(0, 0, width, height)
  ctx.setTransform(scale, 0, 0, scale, width / 2 + x, height / 2 + y)
  ctx.lineCap = 'round'
  ctx.lineWidth = 0.16
  for (const { points, lines } of frame.tracks) {
    for (let i = 1; i < points.length; i++) {
      const [a, b] = points[i - 1], [c, d] = points[i]
      const length = Math.hypot(c - a, d - b)
      if (!length) continue
      for (let j = 0; j < lines.length; j++) {
        const offset = (j - (lines.length - 1) / 2) * ctx.lineWidth / length
        const dx = offset * (b - d), dy = offset * (c - a)
        ctx.strokeStyle = colors[lines[j]]
        ctx.beginPath()
        ctx.moveTo(a - ox + dx, b - oy + dy)
        ctx.lineTo(c - ox + dx, d - oy + dy)
        ctx.stroke()
      }
    }
  }
  for (const group of frame.station_groups ?? []) {
    ctx.beginPath()
    group.forEach((marker, i) => {
      const [x, y] = frame.stations[marker].at
      if (i === 0) ctx.moveTo(x - ox, y - oy)
      else ctx.lineTo(x - ox, y - oy)
    })
    ctx.lineWidth = 0.12
    ctx.strokeStyle = '#192230'
    ctx.stroke()
    ctx.lineWidth = 0.06
    ctx.strokeStyle = '#fff'
    ctx.stroke()
  }
  ctx.lineWidth = 0.04
  ctx.fillStyle = '#fff'
  ctx.strokeStyle = '#192230'
  for (const station of frame.stations) {
    ctx.beginPath()
    ctx.arc(station.at[0] - ox, station.at[1] - oy, station.lines.length > 1 ? 0.14 : 0.1, 0, Math.PI * 2)
    ctx.fill()
    ctx.stroke()
  }
}

export function transition(canvas: HTMLCanvasElement, svg: SVGSVGElement, result: Result,
  progress: { current: number }, target: number, show: (geo: boolean) => SVGSVGElement) {
  const preference = window.matchMedia('(prefers-reduced-motion: reduce)')
  const ctx = canvas.getContext('2d')
  const finish = () => {
    progress.current = target
    canvas.hidden = true
    show(target === 0).style.visibility = ''
  }
  if (!ctx || preference.matches || progress.current === target) {
    finish()
    return
  }
  const from = bounds(result.geoSvg), to = bounds(result.svg)
  const morph = createMorph(result.network, result.map)
  const strokes = new Map<string, string>()
  for (const path of svg.querySelectorAll('[data-line]')) {
    strokes.set(path.getAttribute('data-line')!, path.getAttribute('stroke')!)
  }
  const colors = result.map.lines.map(line => strokes.get(line.id) ?? line.color)
  const paper = svg.querySelector('rect')!.getAttribute('fill')!
  canvas.hidden = false
  canvas.width = Math.max(1, Math.round(canvas.clientWidth * window.devicePixelRatio))
  canvas.height = Math.max(1, Math.round(canvas.clientHeight * window.devicePixelRatio))

  const start = performance.now()
  let request = 0
  const initial = progress.current
  function tick(now: number) {
    const p = advance(initial, target, Math.max(0, now - start), preference.matches)
    progress.current = p
    if (p === target) return finish()
    const frame = morph.frame(p)
    paint(ctx!, frame, camera(from, to, p), colors, paper)
    const opacity = frame.labels[0]?.opacity ?? 0
    canvas.style.opacity = String(1 - opacity)
    show(p < 0.5).style.visibility = opacity ? '' : 'hidden'
    request = requestAnimationFrame(tick)
  }
  function reduce() {
    cancelAnimationFrame(request)
    finish()
  }
  preference.addEventListener('change', reduce)
  tick(start)
  return () => {
    preference.removeEventListener('change', reduce)
    cancelAnimationFrame(request)
  }
}
