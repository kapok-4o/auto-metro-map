import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { KeyboardEvent, RefObject } from 'react'
import type { Result } from './engine.ts'
import type { Locale } from './language.ts'
import type { MapStation } from './morph/model.ts'
import { stationSearch } from './locales.ts'
import './search.css'

type Props = {
  input: RefObject<HTMLInputElement | null>
  result: Result
  locale: Locale
  editing: boolean
  select: (station: MapStation) => void
  focusMap: () => void
}

function fold(text: string) {
  return text.normalize('NFKC').trim().toLowerCase()
}

function distinctStations(map: Result['map']) {
  if (!map.station_groups?.length) return map.stations
  // Split markers share an ID. Combine their services without changing the drawing.
  const byId = new Map<string, MapStation>()
  for (const marker of map.stations) {
    const first = byId.get(marker.id)
    byId.set(marker.id, first
      ? { ...first, lines: [...new Set([...first.lines, ...marker.lines])] }
      : marker)
  }
  return [...byId.values()]
}

function indexStations({ map, network, language }: Result) {
  const originals = new Map(network.stations.map(s => [s.id, s]))
  const labels = new Map(map.labels.map(label => [label.station, label.text.join(' ')]))
  // The drawing also includes new stops, and some stations have no printed label.
  return distinctStations(map).map((station, index) => {
    const original = originals.get(station.id)
    const name = labels.get(station.id) || original?.names?.[language] || original?.name || station.id
    const values = [station.id, name, original?.name ?? '', ...Object.values(original?.names ?? {})]
    return { station, name, values, fields: values.map(fold), id: 'station-option-' + index }
  })
}

function matches(stations: ReturnType<typeof indexStations>, query: string) {
  const term = fold(query)
  return stations.flatMap(entry => {
    const { fields, values } = entry
    const match = fields.findIndex(field => field.includes(term))
    if (match === -1) return []
    // Prefer an exact ID, even when it is a single letter in many other names.
    const rank = !term || fields[0] === term ? 0 : fields.includes(term) ? 1
      : fields.some(field => field.startsWith(term)) ? 2 : 3
    return [{ ...entry, rank, alias: match > 1 ? values[match] : undefined }]
  }).sort((a, b) => a.rank - b.rank)
}

export function StationSearch({ input, result, locale, editing, select, focusMap }: Props) {
  const t = stationSearch[locale]
  const [query, setQuery] = useState<string>()
  const [index, setIndex] = useState(0)
  const current = useRef<HTMLLIElement>(null)
  const open = query !== undefined
  const stations = useMemo(() => indexStations(result), [result])
  const options = useMemo(() => query === undefined ? [] : matches(stations, query), [stations, query])
  const position = Math.min(index, options.length - 1)
  const active = options[position]

  useLayoutEffect(() => {
    current.current?.scrollIntoView({ block: 'nearest' })
  }, [active])

  function choose(station: MapStation) {
    select(station)
    focusMap()
  }

  function keyDown(event: KeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing || event.ctrlKey || event.metaKey || event.altKey) return
    switch (event.key) {
      case 'ArrowDown': case 'ArrowUp': {
        const count = options.length
        const step = event.key === 'ArrowDown' ? 1 : -1
        if (count) setIndex((position + step + count) % count)
        break
      }
      case 'Enter':
        if (active) choose(active.station)
        break
      case 'Escape': focusMap(); break
      default: return
    }
    event.preventDefault()
    event.stopPropagation()
  }

  return <div className="station-search">
    <div className="search-field">
      <input ref={input} type="search" role="combobox" autoComplete="off" spellCheck={false}
        aria-label={t.label} placeholder={t.placeholder} aria-keyshortcuts="/"
        aria-autocomplete="list" aria-expanded={open} aria-controls="station-options"
        aria-activedescendant={active?.id} aria-describedby="search-hint"
        value={query ?? ''} onFocus={() => setQuery('')} onBlur={() => { setQuery(undefined); setIndex(0) }}
        onChange={event => { setQuery(event.target.value); setIndex(0) }} onKeyDown={keyDown} />
      {!open && <kbd aria-hidden="true">/</kbd>}
    </div>
    <p id="search-hint" hidden={!open}>{editing ? t.add : t.browse}</p>
    <ul id="station-options" role="listbox" aria-label={t.label} hidden={!open || !options.length}
      onMouseDown={event => event.preventDefault()}>
      {options.map(option => {
        const { station, name, alias, id } = option
        return <li key={station.id} id={id} role="option" aria-selected={option === active}
          ref={option === active ? current : null} onClick={() => choose(station)}>
          <b>{name}</b>{alias && ' · ' + alias} <small>{station.id}</small>
          <span>{station.lines.map(i => {
            const line = result.map.lines[i]
            return <span key={i} style={{ borderColor: line.color }}>{line.name || line.short || line.id}</span>
          })}</span>
        </li>
      })}
    </ul>
    <div role="status">{open && !options.length && t.empty}</div>
  </div>
}
