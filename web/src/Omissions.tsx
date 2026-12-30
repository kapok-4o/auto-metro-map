import { memo } from 'react'
import type { Result } from './engine.ts'
import type { Locale } from './language.ts'
import { omissions } from './locales.ts'

function identified(id: string, name?: string) {
  const text = name?.trim()
  return text && text !== id ? `${text} (${id})` : id
}

function Group({ id, title, items }: { id: string; title: string; items: string[] }) {
  if (!items.length) return null
  return <div>
    <h2 id={id} style={{ fontSize: 'inherit' }}>{title} ({items.length})</h2>
    <ul aria-labelledby={id} style={{ margin: '4px 0', paddingInlineStart: '1.4em' }}>
      {items.map((item, i) => <li key={i}>{item}</li>)}
    </ul>
  </div>
}

export const Omissions = memo(function Omissions({ result, locale }: { result: Result; locale: Locale }) {
  const { map, network, language } = result
  const { termini = [], walks = [] } = map.paper_omissions ?? {}
  // A station with several markers needs only one printed name.
  const missing = new Set(map.stations.map(s => s.id))
  const total = missing.size
  for (const label of map.labels) missing.delete(label.station)
  const count = missing.size + termini.length + walks.length
  if (!count) return null

  const t = omissions[locale]
  const { labelled, stations } = map.label_coverage ?? { labelled: total - missing.size, stations: total }
  const names = new Map(network.stations.map(s => [s.id, language ? s.names?.[language] : s.name]))
  const lines = new Map(map.lines.map(line => [line.id, line.short || line.name]))
  const station = (id: string) => identified(id, names.get(id))

  return <details id="omissions" style={{ width: 'min(1040px, 94vw)', margin: '0 auto 6px', overflowWrap: 'anywhere' }}>
    <summary style={{ cursor: 'pointer', color: 'var(--accent)', padding: '6px 0' }}>
      <strong>{t.title} ({count})</strong> · {t.coverage} {labelled} / {stations}
    </summary>
    <div tabIndex={0} role="region" aria-label={t.title} style={{
      display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(min(100%, 16rem), 1fr))',
      gap: 12, maxHeight: '30dvh', overflow: 'auto', background: 'var(--panel)', borderRadius: 10, padding: 12,
    }}>
      <Group id="missing-names" title={t.names} items={[...missing].map(station)} />
      <Group id="missing-termini" title={t.termini} items={termini.map(([stop, line]) =>
        `${station(stop)} · ${t.line} ${identified(line, lines.get(line))}`)} />
      <Group id="missing-walks" title={t.walks} items={walks.map(([a, b]) =>
        station(a) + t.between + station(b))} />
    </div>
  </details>
})
