import { copy } from './copy.ts'
import type { NewLine, Stop } from './engine.ts'
import type { Locale } from './language.ts'
import type { Map as Drawing, Point } from './morph/index.ts'

const colors = ['#db3e69', '#078378', '#7961d1', '#e66a13', '#1677bd']

export function newLine(map: Drawing, locale: Locale): NewLine {
  let n = 1
  while (map.lines.some(line => line.id === 'N' + n || line.short === 'N' + n)) n++
  const id = 'N' + n
  return { id, short: id, name: copy[locale].newLine(n), color: colors[(n - 1) % colors.length], stops: [] }
}

export function appendStop(map: Drawing, line: NewLine, locale: Locale, station: string | undefined, at: Point) {
  const { stops } = line
  let stop: Stop
  if (station !== undefined) {
    if (stops.at(-1)?.id === station) return line
    stop = { id: station }
  } else {
    let n = 1
    const taken = (id: string) => stops.some(s => s.id === id) || map.stations.some(s => s.id === id)
    while (taken(line.id + '-' + n)) n++
    stop = { id: line.id + '-' + n, name: copy[locale].newStop(n), at }
  }
  return { ...line, stops: [...stops, stop] }
}

export function stationName(map: Drawing, id: string, fallback: string) {
  return map.labels.find(label => label.station === id)?.text.join(' ') || fallback || id
}
