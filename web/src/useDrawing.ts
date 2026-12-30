import { useEffect, useRef, useState } from 'react'
import { defaults, type NewLine, type Options, type Result, type Stop } from './engine.ts'
import type { Problem } from './network.ts'
import { rememberLine } from './replay.ts'
import type { Project, Reply, Request, Source } from './worker.ts'

let worker: Worker | undefined

type Snapshot = { project: Project; result: Result }

export function useDrawing(initial: Source) {
  const [project, setProject] = useState<Project>({ source: initial, options: defaults, lines: [] })
  const [history, setHistory] = useState<{ entries: Snapshot[]; index: number }>({ entries: [], index: 0 })
  const shown = history.entries.at(history.index)
  const [draft, setDraft] = useState<NewLine>()
  const [undone, setUndone] = useState<Stop[]>([])
  const [preview, setPreview] = useState<{ draft: NewLine; result: Result }>()
  const [problem, setProblem] = useState<Problem>()
  const [pending, setPending] = useState(true)
  const sequence = useRef(0)
  const version = useRef(0)

  // Each entry is a prefix of the confirmed lines. Only advance the cursor
  // once a snapshot is available, so a failed replay leaves both directions intact.
  function accept(snapshot: Snapshot, branch = false) {
    const { project } = snapshot
    setProject(project)
    setHistory(({ entries }) => {
      const index = project.lines.length
      const next = entries[0]?.project.source === project.source
        ? entries.slice(0, branch ? index : undefined) : []
      next[index] = snapshot
      return { entries: next, index }
    })
  }

  // A dropped file can replace the city even during a draft. Keep the draft
  // available until that file has actually loaded.
  const activeDraft = project === shown?.project ? draft : undefined
  const ready = !!activeDraft && activeDraft === preview?.draft
  useEffect(() => {
    const draft = activeDraft
    if (shown?.project === project && (!draft || draft.stops.length < 2 || ready)) {
      setPending(false)
      return
    }
    const id = ++sequence.current
    setPending(true)
    const adjusting = !draft && project.source === shown?.project.source && project.lines === shown.project.lines
    const thread = worker ??= new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' })
    let running = false
    const timer = window.setTimeout(() => {
      const old = shown?.project.options
      const themeOnly = adjusting && old && old.spread === project.options.spread &&
        old.style === project.options.style && old.bilingual === project.options.bilingual &&
        old.language === project.options.language && old.text_size === project.options.text_size &&
        old.target_aspect_ratio === project.options.target_aspect_ratio
      let base
      if (shown && (draft || themeOnly)) {
        const { map, network, language, languages, spread } = shown.result
        base = { map, network, language, languages, spread }
      }
      running = true
      thread.postMessage({ id, ...project, draft, base } satisfies Request)
    }, adjusting ? 90 : 0)

    function failed(error: Problem) {
      running = false
      if (draft) setPreview(undefined)
      setProblem(error)
      setPending(false)
      if (shown) setProject(shown.project)
    }
    thread.onmessage = ({ data }: MessageEvent<Reply>) => {
      if (!running || data.id !== id) return
      running = false
      if ('problem' in data) return failed(data.problem)
      const { result } = data
      if (draft) {
        setPreview({ draft, result })
      } else {
        if (project.source !== shown?.project.source) edit()
        const { language, spread } = result
        const accepted = language === project.options.language && spread === project.options.spread
          ? project : { ...project, options: { ...project.options, language, spread } }
        accept({ project: accepted, result })
      }
      setPending(false)
    }
    thread.onerror = () => {
      if (!running) return
      thread.terminate()
      worker = undefined
      failed({ code: 'engine', field: '' })
    }
    return () => {
      window.clearTimeout(timer)
      thread.onmessage = thread.onerror = null
      // A synchronous route can take seconds on a dense map. There is no
      // interrupt inside Wasm, so abandon obsolete work at the worker boundary.
      if (running && draft) {
        thread.terminate()
        worker = undefined
      }
      running = false
    }
  }, [project, activeDraft, ready, shown])

  function edit(next?: NewLine, remaining: Stop[] = []) {
    if (next && next === draft) return
    setProblem(undefined)
    setUndone(remaining)
    if (!next || next.stops.length < 2 || next.stops.length < (draft?.stops.length ?? 0)) setPreview(undefined)
    setDraft(next)
  }

  // Commit the actual preview, never a late reply for an earlier sequence.
  function confirm() {
    if (!ready || !preview || !shown) return
    const line = rememberLine(shown.result.map, preview.result.map, preview.draft, preview.result.preview?.level ?? 0)
    const next = { ...project, lines: [...project.lines, line] }
    accept({ project: next, result: preview.result }, true)
    edit()
  }

  function move(offset: -1 | 1) {
    const index = history.index + offset
    const target = history.entries[index]
    if (!target || pending || project !== shown?.project) return
    setProblem(undefined)
    if (target.project.options === project.options) {
      setProject(target.project)
      setHistory({ ...history, index })
    } else {
      setProject({ ...project, lines: target.project.lines })
    }
  }

  function undo() {
    if (!draft) return move(-1)
    const stop = draft.stops.at(-1)
    if (stop) edit({ ...draft, stops: draft.stops.slice(0, -1) }, [...undone, stop])
  }

  function redo() {
    if (!draft) return move(1)
    const stop = undone.at(-1)
    if (stop) edit({ ...draft, stops: [...draft.stops, stop] }, undone.slice(0, -1))
  }

  function select(city: string, input: File | string) {
    setProblem(undefined)
    const source = { city, input, key: ++version.current }
    setProject({ source, options: { ...project.options, language: '', bilingual: false }, lines: [] })
  }

  function change(update: Partial<Options>) {
    setProblem(undefined)
    setProject({ ...project, options: { ...project.options, ...update } })
  }

  const canUndo = draft ? !!activeDraft && draft.stops.length > 0 : history.index > 0
  const canRedo = draft ? !!activeDraft && undone.length > 0 : history.index + 1 < history.entries.length
  return { project, shown, draft, edit, ready, confirm, undo, redo, canUndo, canRedo, select, change, problem, setProblem,
    result: preview?.result ?? shown?.result, pending: pending || (!!shown && project !== shown.project) }
}
