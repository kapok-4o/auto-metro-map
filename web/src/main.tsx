import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { newLine, appendStop, stationName } from './editor.ts'
import { useDrawing } from './useDrawing.ts'
import { fit, zoomAt } from './view.ts'
import type { Source } from './worker.ts'
import { chooseLocale, cityName, languageName, locales } from './language.ts'
import { copy, explain, setDocumentLocale } from './copy.ts'
import { download, pngOptions, pngScales } from './export.ts'
import type { PngScale } from './export.ts'
import { paperPresets } from './engine.ts'
import { Icon, Logo } from './Icon.tsx'
import { Omissions } from './Omissions.tsx'
import { Viewport } from './Viewport.tsx'
import './styles.css'

const examples = import.meta.glob<string>('../../examples/{chengdu,london,tiny,vienna}.json', { eager: true, query: '?url', import: 'default' })
const cities = new Map(Object.entries(examples).map(([file, url]) => [
  file.split('/').pop()!.slice(0, -5), new URL(url, document.baseURI).href,
]))
const initial: Source = { city: 'vienna', input: cities.get('vienna')!, key: 0 }
const papers = Object.keys(paperPresets) as (keyof typeof paperPresets)[]

function Slider({ label, value, min, max, unit, change }: {
  label: string; value: number; min: number; max: number; unit: string; change: (value: number) => void
}) {
  return <label className="slider">
    <span>{label}<span className="value">{value}{unit}</span></span>
    <input type="range" aria-label={label} min={min} max={max} value={value}
      aria-valuetext={value + unit} onChange={event => change(event.target.valueAsNumber)} />
  </label>
}

function App() {
  const [locale, setLocale] = useState(() => chooseLocale(navigator.languages.length ? navigator.languages : [navigator.language]))
  const t = copy[locale]
  const { project, shown, result, draft, edit, ready, confirm, undo, redo, canUndo, canRedo, select, change,
    problem, setProblem, pending } = useDrawing(initial)
  const { options, source } = project
  const [geo, setGeo] = useState(false)
  const [view, setView] = useState(fit)
  const [selected, setSelected] = useState<string>()
  const [panel, setPanel] = useState<'options' | 'save' | null>(null)
  const [saving, setSaving] = useState(false)
  const [scale, setScale] = useState<PngScale>(1)
  const [dropping, setDropping] = useState(false)
  const input = useRef<HTMLInputElement>(null)
  const stage = useRef<HTMLElement>(null)
  const settingsToggle = useRef<HTMLButtonElement>(null)
  const exportToggle = useRef<HTMLButtonElement>(null)
  const city = shown?.project.source.city
  const title = city ? cityName(city, locale) : result?.map.name || t.map
  const disabled = pending || saving || !result
  const historyDisabled = saving || (!draft && pending)
  const markers = result?.map.stations.filter(s => s.id === selected) ?? []
  const station = markers[0]
  const services = [...new Set(markers.flatMap(s => s.lines))]
  const extraMarkers = result?.map.station_groups?.reduce((n, group) => n + group.length - 1, 0) ?? 0
  const original = result?.network.stations.find(s => s.id === selected)
  const selectedPaper = papers.find(key => paperPresets[key] === options.target_aspect_ratio) ?? 'city'
  const aspect = result?.map.aspect
  const exportSvg = geo ? result?.geoSvg : result?.svg
  const exportScales = exportSvg ? pngOptions(exportSvg) : []
  const exportScale = scale !== 'fit' && exportScales.some(n => n === scale) ? scale : exportScales[0] ?? 'fit'

  useLayoutEffect(() => {
    const image = document.getElementById('startup-map')
    if (shown) image?.remove()
    else if (image && stage.current) image.style.height = `${stage.current.clientHeight}px`
  }, [shown])

  useEffect(() => setDocumentLocale(document, locale), [locale])

  useEffect(() => {
    setView(fit)
    setSelected(undefined)
  }, [shown?.project.source.key])

  useEffect(() => {
    setGeo(false)
    setView(fit)
  }, [shown?.project.options.target_aspect_ratio])

  function step(action: () => void) {
    setSelected(undefined)
    action()
  }

  useEffect(() => {
    function keyDown(event: KeyboardEvent) {
      if (historyDisabled || event.defaultPrevented || event.isComposing || event.altKey) return
      if (!event.ctrlKey && !event.metaKey) return
      const target = event.target
      if (target instanceof Element && (target.closest('input, textarea, select') ||
          target instanceof HTMLElement && target.isContentEditable)) return
      const key = event.key.toLowerCase()
      if (key !== 'z' && !(key === 'y' && event.ctrlKey && !event.shiftKey)) return
      const forward = event.shiftKey || key === 'y'
      if (forward ? !canRedo : !canUndo) return
      event.preventDefault()
      step(forward ? redo : undo)
    }
    window.addEventListener('keydown', keyDown)
    return () => window.removeEventListener('keydown', keyDown)
  })

  function open(files: FileList | null) {
    if (!files?.length) return
    if (files.length > 1) return setProblem({ code: 'single', field: '' })
    setPanel(null)
    select('', files[0])
  }

  async function save(format: 'svg' | 'png') {
    if (!exportSvg || disabled) return
    setProblem(undefined)
    setSaving(true)
    try {
      await download(exportSvg, title, format, exportScale)
      exportToggle.current?.focus()
      setPanel(null)
    } catch {
      setProblem({ code: 'export', field: '' })
    } finally {
      setSaving(false)
    }
  }

  function pick(id: string | undefined, at: [number, number]) {
    if (draft && result) edit(appendStop(result.map, draft, locale, id, at))
    else setSelected(id)
  }

  function startLine() {
    if (!result || disabled) return
    setGeo(false)
    setSelected(undefined)
    setPanel(null)
    if (extraMarkers) return setProblem({ code: 'split', field: '' })
    edit(newLine(result.map, locale))
  }

  const historyButtons = <div className="segments">
    <button title={t.undo} aria-label={t.undo} aria-keyshortcuts="Control+z Meta+z"
      disabled={historyDisabled || !canUndo} onClick={() => step(undo)}>
      <Icon name="undo" />{draft && <span className="wide">{t.undo}</span>}
    </button>
    <button title={t.redo} aria-label={t.redo} aria-keyshortcuts="Control+Shift+z Meta+Shift+z Control+y"
      disabled={historyDisabled || !canRedo} onClick={() => step(redo)}>
      <span style={{ display: 'flex', transform: 'scaleX(-1)' }}><Icon name="undo" /></span>
      {draft && <span className="wide">{t.redo}</span>}
    </button>
  </div>

  const zoom = <div className="zoom">
    <button title={t.minus} aria-label={t.minus} disabled={view.zoom <= 0.25}
      onClick={() => setView(v => zoomAt(v, fit, 0.8))}><Icon name="minus" /></button>
    <button title={t.fit} aria-label={t.fit} onClick={() => setView(fit)}>
      <Icon name="fit" /><span>{Math.round(view.zoom * 100)}%</span>
    </button>
    <button title={t.plus} aria-label={t.plus} disabled={view.zoom >= 16}
      onClick={() => setView(v => zoomAt(v, fit, 1.25))}><Icon name="plus" /></button>
  </div>

  return <div className="app" data-dark={options.dark}
    onKeyDown={event => {
      if (event.key !== 'Escape' || event.nativeEvent.isComposing || event.defaultPrevented) return
      if (panel) {
        const toggle = panel === 'options' ? settingsToggle : exportToggle
        setPanel(null)
        toggle.current?.focus()
      } else if (draft) edit()
      else setSelected(undefined)
    }}
    onDragOver={event => {
      event.preventDefault()
      if (event.dataTransfer.types.includes('Files')) setDropping(true)
    }}
    onDragLeave={event => {
      if (!(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget)) setDropping(false)
    }}
    onDrop={event => {
      event.preventDefault()
      setDropping(false)
      open(event.dataTransfer.files)
    }}>
    <main ref={stage} onPointerDown={() => setPanel(null)} onFocus={() => setPanel(null)}>
      {shown && result && <Viewport key={shown.project.source.key} {...{ result, geo, draft, ready, locale, title, view, setView, pick }}
        lineAction={draft ? ready ? confirm : undefined : startLine} fixed={draft && shown.result.svg} />}
      {station && result && <section className="station" aria-live="polite">
        <div>
          <h2>{stationName(result.map, station.id, original?.names?.[result.language] || original?.name || '')}</h2>
          <ul>{services.map(i => {
            const line = result.map.lines[i]
            return <li key={i}><i style={{ backgroundColor: line.color }} />{line.name || line.short}</li>
          })}</ul>
        </div>
        <button aria-label={t.close} onClick={() => setSelected(undefined)}><Icon name="close" /></button>
      </section>}
      <div className="status" role="status">
        {pending ? (draft ? t.stops(draft.stops.length) : t.loading)
          : ready && result?.preview && t.preview(result.preview.level, result.preview.compromised)}
      </div>
      {problem && <div className="error" role="alert">
        {explain(problem, locale)}
        <button aria-label={t.close} onClick={() => setProblem(undefined)}><Icon name="close" /></button>
      </div>}
    </main>
    <div aria-live="polite">
      {shown?.project.source === source && result && <Omissions result={result} locale={locale} />}
    </div>
    <footer>
      <input hidden ref={input} type="file" accept=".json,application/json" onChange={event => {
        open(event.target.files)
        event.target.value = ''
      }} />
      {draft ? <div className="bar editing">
        <div className="instructions" role="status">
          <b style={{ borderColor: draft.color }}>{draft.short}</b>
          {t.draw} <span>{t.stops(draft.stops.length)}</span>
        </div>
        {zoom}
        <button onClick={() => edit()}>{t.cancel}</button>
        {historyButtons}
        <button className="primary" aria-keyshortcuts="Control+Enter Meta+Enter" disabled={!ready} onClick={confirm}>{t.done}</button>
      </div> : <div className="bar">
        <div className="brand" title={t.title}><Logo /></div>
        <label className="select city">
          <select aria-label={t.city} value={source.city} onChange={event => {
            setPanel(null)
            select(event.target.value, cities.get(event.target.value)!)
          }}>
            {!source.city && <option value="" disabled>{source.input instanceof File ? source.input.name : title}</option>}
            {[...cities.keys()].map(key => <option key={key} value={key}>{cityName(key, locale)}</option>)}
          </select>
          <Icon name="chevron" />
        </label>
        <div className="segments modes">
          {[true, false].map(value => <button key={String(value)} aria-pressed={geo === value}
            onClick={() => { setGeo(value); setPanel(null) }}>{value ? t.geo : t.diagram}</button>)}
        </div>
        <button className="mobile switch" title={geo ? t.diagram : t.geo}
          onClick={() => { setGeo(!geo); setPanel(null) }}>
          <Icon name={geo ? 'route' : 'globe'} />{geo ? t.diagram : t.geo}
        </button>
        <button className="primary add" aria-keyshortcuts="Control+Enter Meta+Enter" disabled={disabled}
          onClick={startLine}><Icon name="plus" />{t.add}</button>
        {historyButtons}
        {zoom}
        <button ref={settingsToggle} title={t.options} aria-label={t.options} aria-expanded={panel === 'options'}
          aria-controls="options" onClick={() => setPanel(panel === 'options' ? null : 'options')}>
          <Icon name="settings" />
        </button>
        <button ref={exportToggle} title={t.save} aria-label={t.save} aria-expanded={panel === 'save'}
          aria-controls="save" onClick={() => setPanel(panel === 'save' ? null : 'save')}>
          <Icon name="download" /><span className="wide">{t.save}</span>
        </button>
      </div>}
      <section className="sheet" id="options" hidden={panel !== 'options'} aria-label={t.options}>
        <div className="actions">
          <button onClick={() => input.current?.click()}><Icon name="upload" />{t.open}</button>
          <span className="select">
            <select title={t.language} aria-label={t.language} value={locale}
              onChange={event => setLocale(chooseLocale([event.currentTarget.value]))}>
              {Object.entries(locales).map(([code, name]) => <option key={code} value={code} lang={code}>{name}</option>)}
            </select>
            <Icon name="chevron" />
          </span>
        </div>
        <label>
          <span>{t.paper}</span>
          <span className="select">
            <select value={selectedPaper} onChange={event => {
              const target_aspect_ratio = paperPresets[event.target.value as keyof typeof paperPresets]
              change({ target_aspect_ratio })
            }}>
              {papers.map(key => <option key={key} value={key}>{t.paperSizes[key]}</option>)}
            </select>
            <Icon name="chevron" />
          </span>
        </label>
        {aspect && !pending && Math.abs(aspect.relative_error) > 0.03 && <output className="paper-fit">{t.paperFit(aspect.target, aspect.actual)}</output>}
        <div role="group" aria-label={t.style} className="segments">
          <button aria-pressed={options.style !== 'classic'} onClick={() => change({ style: 'schematic' })}>{t.transit}</button>
          <button aria-pressed={options.style === 'classic'} onClick={() => change({ style: 'classic', bilingual: false })}>{t.classic}</button>
        </div>
        {(options.style ?? 'schematic') === 'schematic' &&
          <div role="group" aria-label={t.stopMarker} className="segments">
            <button aria-pressed={options.stop_marker !== 'tick'} onClick={() => change({ stop_marker: 'dot' })}>{t.dot}</button>
            <button aria-pressed={options.stop_marker === 'tick'} onClick={() => change({ stop_marker: 'tick' })}>{t.tick}</button>
          </div>}
        <label>
          <span>{t.names}</span>
          <span className="select">
            <select value={options.bilingual ? 'zh+en' : options.language} disabled={!result?.languages.length} onChange={event => {
              const bilingual = event.target.value === 'zh+en'
              change({ language: bilingual ? '' : event.target.value, bilingual })
            }}>
              <option value="">{t.original}</option>
              {options.style !== 'classic' && result?.network.stations.some(s => s.names?.en && /\p{Script=Han}/u.test(s.name)) &&
                <option value="zh+en">{t.bilingual}</option>}
              {result?.languages.map(code => <option key={code} value={code}>{languageName(code, locale)}</option>)}
            </select>
            <Icon name="chevron" />
          </span>
        </label>
        <Slider label={t.size} value={Math.round(options.text_size * 40)} unit=" px"
          min={8} max={22} change={value => change({ text_size: value / 40 })} />
        <Slider label={t.spread} value={Math.round(options.spread * 100)} unit="%"
          min={0} max={100} change={value => change({ spread: value / 100 })} />
        <div role="group" aria-label={t.theme} className="segments">
          <button aria-pressed={!options.dark} onClick={() => change({ dark: false })}><Icon name="sun" />{t.light}</button>
          <button aria-pressed={options.dark} onClick={() => change({ dark: true })}><Icon name="moon" />{t.dark}</button>
        </div>
        <div className="mobile">{zoom}</div>
      </section>
      <section className="sheet" id="save" hidden={panel !== 'save'} aria-label={t.save}>
        <div className="scale" role="group" aria-label={t.scale}>
          <span>{t.scale}</span>
          <div className="segments">
            {pngScales.map(n => <button key={n} aria-pressed={exportScale === n} disabled={!exportScales.includes(n)}
              title={exportScales.includes(n) ? undefined : t.sizeLimit} onClick={() => setScale(n)}>{n}×</button>)}
            {exportSvg && !exportScales.length && <span className="value">{t.fitPng}</span>}
          </div>
        </div>
        <div className="actions">
          <button disabled={disabled} onClick={() => save('svg')}><Icon name="download" />SVG</button>
          <button className="primary" disabled={disabled} onClick={() => save('png')}><Icon name="download" />PNG</button>
        </div>
      </section>
      <div className="credits">
        {result && <span className="wide">{t.counts(result.map.lines.length, result.map.stations.length - extraMarkers)}</span>}
        {!city && result?.map.attribution && <span>{result.map.attribution}</span>}
        <a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noreferrer">
          {t.data} © {t.contributors} · ODbL
        </a>
        <a href="https://github.com/kapok-4o/auto-metro-map" target="_blank" rel="noreferrer">{t.code}</a>
      </div>
    </footer>
    {dropping && <div className="drop">{t.drop}</div>}
  </div>
}

createRoot(document.getElementById('root')!).render(<App />)
