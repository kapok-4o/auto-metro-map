import { useEffect, useRef, useState } from 'react'
import { defaults, type NewLine, type Options, type Result } from './engine.ts'
import type { Problem } from './network.ts'
import { rememberLine } from './replay.ts'
import type { Project, Reply, Request, Source } from './worker.ts'

let worker: Worker | undefined

export function useDrawing(initial: Source) {
  const [project, setProject] = useState<Project>({ source: initial, options: defaults, lines: [] })
  const [shown, setShown] = useState<{ project: Project; result: Result }>()
  const [draft, setDraft] = useState<NewLine>()
  const [preview, setPreview] = useState<{ draft: NewLine; result: Result }>()
  const [problem, setProblem] = useState<Problem>()
  const [pending, setPending] = useState(true)
  const history = useRef<{ project: Project; result: Result }[]>([])
  const sequence = useRef(0)
  const version = useRef(0)

  useEffect(() => {
    if (shown?.project === project && (!draft || draft.stops.length < 2)) {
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
      if (data.id !== id) return
      running = false
      if ('problem' in data) return failed(data.problem)
      const { result } = data
      if (draft) {
        setPreview({ draft, result })
      } else {
        history.current = []
        const options = { ...project.options, language: result.language, spread: result.spread }
        const accepted = { ...project, options }
        setProject(accepted)
        setShown({ project: accepted, result })
      }
      setPending(false)
    }
    thread.onerror = () => {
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
    }
  }, [project, draft, shown])

  function edit(next?: NewLine) {
    setProblem(undefined)
    if (!next || next.stops.length < 2 || next.stops.length < (draft?.stops.length ?? 0)) setPreview(undefined)
    setDraft(next)
  }

  // Commit the actual preview, never a late reply for an earlier sequence.
  const ready = !!draft && draft === preview?.draft
  function confirm() {
    if (!ready || !preview || !shown) return
    history.current.push(shown)
    const line = rememberLine(shown.result.map, preview.result.map, preview.draft, preview.result.preview?.level ?? 0)
    const next = { ...project, lines: [...project.lines, line] }
    setProject(next)
    setShown({ project: next, result: preview.result })
    edit()
  }

  function undo() {
    if (draft) edit({ ...draft, stops: draft.stops.slice(0, -1) })
    else {
      setProblem(undefined)
      const last = history.current.pop()
      if (last) {
        setProject(last.project)
        setShown(last)
      } else setProject({ ...project, lines: project.lines.slice(0, -1) })
    }
  }

  function select(city: string, input: File | string) {
    edit()
    const source = { city, input, key: ++version.current }
    setProject({ source, options: { ...project.options, language: '', bilingual: false }, lines: [] })
  }

  function change(update: Partial<Options>) {
    setProblem(undefined)
    setProject({ ...project, options: { ...project.options, ...update } })
  }

  return { project, shown, draft, edit, ready, confirm, undo, select, change, problem, setProblem,
    result: preview?.result ?? shown?.result, pending: pending || (!!shown && project !== shown.project) }
}
