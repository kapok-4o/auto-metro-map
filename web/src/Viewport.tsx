import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { Dispatch, KeyboardEvent, PointerEvent, SetStateAction } from 'react'
import type { Locale } from './language.ts'
import type { NewLine, Result } from './engine.ts'
import { copy } from './copy.ts'
import { stationSearch } from './locales.ts'
import { StationSearch } from './StationSearch.tsx'
import { transition } from './transition.ts'
import { bounds, fit, fromGrid, gesture, pan, projection, reframe, toGrid, zoomAt } from './view.ts'
import type { Point, View } from './view.ts'

function localPoint(element: HTMLElement, event: Point) {
  const rect = element.getBoundingClientRect()
  return { x: event.x - rect.left - rect.width / 2, y: event.y - rect.top - rect.height / 2 }
}

type Props = {
  result: Result
  fixed?: string
  geo: boolean
  draft?: NewLine
  ready: boolean
  title: string
  locale: Locale
  view: View
  setView: Dispatch<SetStateAction<View>>
  pick: (station: string | undefined, at: [number, number]) => void
  lineAction?: () => void
}

function distance(a: Point, b: Point) {
  return Math.hypot(a.x - b.x, a.y - b.y)
}

// Only the core's XML is mounted. Names and ids have already been escaped
// by the renderer. Match text by label order, as some stations lack labels.
function drawing(result: Result, geo: boolean, fixed?: string) {
  const text = geo ? result.geoSvg : result.svg
  const xml = new DOMParser().parseFromString(text, 'image/svg+xml')
  const svg = document.importNode(xml.querySelector('svg')!, true)
  if (fixed) {
    const { x, y, width, height } = reframe(bounds(fixed), bounds(text))
    svg.setAttribute('viewBox', `${x} ${y} ${width} ${height}`)
  }
  svg.querySelectorAll('#labels > text').forEach((label, i) => {
    label.setAttribute('data-station', result.map.labels[i].station)
  })
  return svg
}

export function Viewport({ result, fixed, geo, draft, ready, title, locale, view, setView, pick, lineAction }: Props) {
  const area = useRef<HTMLDivElement>(null)
  const search = useRef<HTMLInputElement>(null)
  const image = useRef<HTMLDivElement>(null)
  const canvas = useRef<HTMLCanvasElement>(null)
  const fingers = useRef(new Map<number, Point>())
  const tap = useRef<{ point: Point; station?: string } | null>(null)
  const lastTap = useRef<{ point: Point; time: number } | null>(null)
  const progress = useRef(geo ? 0 : 1)
  const [cursor, setCursor] = useState<Point>()
  const [size, setSize] = useState({ width: 0, height: 0 })
  const box = bounds(fixed ?? (geo ? result.geoSvg : result.svg))
  const transform = projection(box, size.width, size.height, view)
  const zoom = (factor: number) => setView(v => zoomAt(v, fit, factor))

  useLayoutEffect(() => {
    const host = image.current!
    let current: boolean | undefined
    function show(geography: boolean) {
      if (current !== geography) {
        host.replaceChildren(drawing(result, geography, fixed))
        current = geography
      }
      return host.firstElementChild as SVGSVGElement
    }
    return transition(canvas.current!, show(geo), result, progress, geo ? 0 : 1, show)
  }, [geo, result, fixed])

  useLayoutEffect(() => {
    const element = area.current!
    const observer = new ResizeObserver(() => setSize({ width: element.clientWidth, height: element.clientHeight }))
    observer.observe(element)
    return () => observer.disconnect()
  }, [])

  useEffect(() => {
    const element = area.current!
    function wheel(event: WheelEvent) {
      event.preventDefault()
      const point = localPoint(element, event)
      const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? element.clientHeight : 1
      const factor = Math.exp(-event.deltaY * unit * (event.ctrlKey ? 0.01 : 0.002))
      setView(v => zoomAt(v, point, factor))
    }
    element.addEventListener('wheel', wheel, { passive: false })
    return () => element.removeEventListener('wheel', wheel)
  }, [setView])

  function start(event: PointerEvent<HTMLDivElement>) {
    if (event.button !== 0) return
    const element = event.currentTarget
    setCursor(undefined)
    element.setPointerCapture(event.pointerId)
    const point = localPoint(element, event.nativeEvent)
    const points = fingers.current
    points.set(event.pointerId, point)
    // Capture changes the target of pointerup. Remember the label under
    // pointerdown, and disqualify both pointers as soon as a pinch starts.
    const station = (event.target as Element).closest('[data-station]')?.getAttribute('data-station') ?? undefined
    tap.current = points.size === 1 && canvas.current?.hidden ? { point, station } : null
    if (!tap.current) lastTap.current = null
  }

  function move(event: PointerEvent<HTMLDivElement>) {
    const points = fingers.current
    const point = localPoint(event.currentTarget, event.nativeEvent)
    if (!points.has(event.pointerId)) {
      if (draft && event.pointerType === 'mouse') setCursor(point)
      return
    }
    if (tap.current && distance(tap.current.point, point) < 6) return
    tap.current = lastTap.current = null
    const before = [...points.values()]
    points.set(event.pointerId, point)
    const after = [...points.values()]
    setView(v => gesture(v, before, after))
  }

  function end(event: PointerEvent<HTMLDivElement>) {
    const pressed = tap.current
    tap.current = null
    if (!fingers.current.delete(event.pointerId) || !pressed || !transform.scale) return
    const point = localPoint(event.currentTarget, event.nativeEvent)
    if (distance(pressed.point, point) >= 6) return
    const last = lastTap.current
    if (!draft && last && event.timeStamp - last.time < 320 && distance(last.point, point) < 24) {
      setView(fit)
      lastTap.current = null
      return
    }
    lastTap.current = draft ? null : { point, time: event.timeStamp }
    let station = pressed.station
    if (station === undefined) {
      // The drawn platform can be offset from its grid point. Prefer the
      // nearest visible marker, and never let it steal a direct label tap.
      let best = event.pointerType === 'touch' ? 13 : 6
      for (const marker of image.current!.querySelectorAll('#stations [data-station]')) {
        const r = marker.getBoundingClientRect()
        const d = Math.hypot(r.left + r.width / 2 - event.clientX, r.top + r.height / 2 - event.clientY)
        if (d < best) {
          best = d
          station = marker.getAttribute('data-station')!
        }
      }
    }
    pick(station, toGrid(point, transform))
  }

  function keyDown(event: KeyboardEvent) {
    if (event.nativeEvent.isComposing) return
    if (event.key === 'Enter' && (event.ctrlKey || event.metaKey) && !event.altKey && lineAction) {
      event.preventDefault()
      if (!event.repeat) lineAction()
      return
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return
    switch (event.key) {
      case '/': search.current?.focus(); break
      case '+': case '=': zoom(1.25); break
      case '-': zoom(0.8); break
      case '0': case 'Home': setView(fit); break
      case 'ArrowUp': setView(v => pan(v, 0, -48)); break
      case 'ArrowDown': setView(v => pan(v, 0, 48)); break
      case 'ArrowLeft': setView(v => pan(v, -48, 0)); break
      case 'ArrowRight': setView(v => pan(v, 48, 0)); break
      default: return
    }
    event.preventDefault()
  }

  const stops = draft?.stops.flatMap(stop => {
    const at = stop.at ?? result.map.stations.find(s => s.id === stop.id)?.at
    if (!at) return []
    const p = fromGrid(at, transform)
    return [{ x: size.width / 2 + p.x, y: size.height / 2 + p.y }]
  }) ?? []
  const guide = ready ? stops.slice(-1) : stops.slice()
  if (cursor && guide.length) guide.push({ x: cursor.x + size.width / 2, y: cursor.y + size.height / 2 })

  const map = <div ref={area} className="viewport" data-editing={!!draft} tabIndex={0} role="region"
    aria-label={title} aria-describedby="hint" onKeyDown={keyDown} onPointerDown={start} onPointerMove={move}
    onPointerLeave={() => setCursor(undefined)} onPointerUp={end} onLostPointerCapture={event => fingers.current.delete(event.pointerId)}
    onPointerCancel={event => { fingers.current.delete(event.pointerId); tap.current = null }}>
    <span className="sr" id="hint">{copy[locale].hint} {stationSearch[locale].map}</span>
    <div className="scene" style={{ transform: `translate(${view.x}px, ${view.y}px) scale(${view.zoom})` }}>
      <div className="image" ref={image} />
      <canvas hidden ref={canvas} />
    </div>
    {draft && guide.length > 1 && <svg className="guide" aria-hidden="true">
      <polyline fill="none" stroke={draft.color} strokeWidth="3" strokeDasharray="6 5"
        points={guide.map(p => p.x + ',' + p.y).join(' ')} />
    </svg>}
    {draft && stops.map(({ x, y }, i) =>
      <i key={i} className="waypoint" style={{ color: draft.color, left: x, top: y }} />)}
  </div>

  return <>
    {map}
    <StationSearch input={search} result={result} locale={locale} editing={!!draft}
      select={station => pick(station.id, station.at)} focusMap={() => area.current?.focus()} />
  </>
}
