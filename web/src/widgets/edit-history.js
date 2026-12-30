// The longest common subsequence of station IDs gives the most visits we can
// keep in order, hence the fewest insertions and deletions.
function commonLengths(a, b, startA, startB) {
  const rows = a.length - startA, cols = b.length - startB
  const lengths = Array.from({ length: rows + 1 }, () => new Uint32Array(cols + 1))
  for (let i = rows - 1; i >= 0; i--) {
    for (let j = cols - 1; j >= 0; j--) {
      lengths[i][j] = a[startA + i].id === b[startB + j].id
        ? 1 + lengths[i + 1][j + 1]
        : Math.max(lengths[i + 1][j], lengths[i][j + 1])
    }
  }
  return (i, j) => lengths[i - startA][j - startB]
}

/**
 * Compare two drafts of the same line. Indices are zero-based, with null on
 * the missing side. Stop references belong to the read-only input snapshots.
 * @param {Readonly<import('../engine.ts').NewLine>} before
 * @param {Readonly<import('../engine.ts').NewLine>} after
 */
export function diffDrafts(before, after) {
  const lineChanges = ['name', 'short', 'color']
    .filter(field => before[field] !== after[field])
    .map(field => ({ field, before: before[field], after: after[field] }))
  const a = before.stops, b = after.stops
  const ids = b.map(stop => stop.id)
  const edits = []
  let longest
  let j = 0
  function insert() {
    edits.push({ kind: 'insert', beforeIndex: null, afterIndex: j, before: null, after: b[j] })
    j++
  }

  for (const [i, from] of a.entries()) {
    // Prefer the earliest old visit, then the earliest new one. A later
    // occurrence of the same ID can only leave a shorter or equal suffix.
    const match = ids.indexOf(from.id, j)
    // Only build the table when matching would skip other visits.
    if (match > j) longest ??= commonLengths(a, b, i, j)
    if (match < 0 || (match > j && 1 + longest(i + 1, match + 1) < longest(i, j))) {
      edits.push({ kind: 'delete', beforeIndex: i, afterIndex: null, before: from, after: null })
      continue
    }
    while (j < match) insert()
    const to = b[j]
    edits.push({
      kind: 'keep', beforeIndex: i, afterIndex: j, before: from, after: to,
      renamed: from.name !== to.name,
      moved: from.at?.[0] !== to.at?.[0] || from.at?.[1] !== to.at?.[1],
    })
    j++
  }
  while (j < b.length) insert()
  return { edits, lineChanges }
}

function element(tag, text) {
  const node = document.createElement(tag)
  if (text !== undefined) node.textContent = text
  return node
}

function button(text) {
  const node = element('button', text)
  node.type = 'button'
  return node
}

function lineChange({ field, before, after }) {
  const row = element('p', { name: 'Line name', short: 'Short name', color: 'Line color' }[field])
  row.dataset.field = field
  function value(text) {
    const span = element('span', text)
    if (field === 'color') {
      const swatch = element('i')
      swatch.style.backgroundColor = text
      span.prepend(swatch)
    }
    return span
  }
  row.append(' ', value(before), ' → ', value(after))
  return row
}

function visit(stop, index, moved) {
  const cell = element('td')
  if (!stop) return cell
  cell.dataset.index = index
  const name = element('span', stop.name || stop.id)
  if (moved) name.append(element('small', stop.at ? `(${stop.at.join(', ')})` : 'No position'))
  cell.append(element('b', index + 1), ' ', name)
  return cell
}

function editRow(edit) {
  const row = element('tr')
  row.dataset.kind = edit.kind
  const status = element('td')
  if (edit.renamed) status.append(element('span', 'Renamed'))
  if (edit.moved) status.append(element('span', 'Moved'))
  if (status.childElementCount) {
    row.className = 'updated'
  } else {
    status.append(element('span', { insert: 'Inserted', delete: 'Deleted', keep: 'Kept' }[edit.kind]))
  }
  row.append(visit(edit.before, edit.beforeIndex, edit.moved), status, visit(edit.after, edit.afterIndex, edit.moved))
  return row
}

function unchanged(edit) {
  return edit.kind === 'keep' && !edit.renamed && !edit.moved
}

function stopCount(n, adjective = '') {
  return `${n} ${adjective}stop${n === 1 ? '' : 's'}`
}

function comparison(step, before, after, edits, collapsed) {
  const table = element('table')
  const header = table.createTHead().insertRow()
  header.append(element('th', `Step ${step} · ${stopCount(before.stops.length)}`), element('th', 'Edit'),
    element('th', `Step ${step + 1} · ${stopCount(after.stops.length)}`))
  const body = table.createTBody()
  for (let i = 0; i < edits.length;) {
    if (collapsed && unchanged(edits[i])) {
      const start = i
      while (i < edits.length && unchanged(edits[i])) i++
      const row = body.insertRow()
      row.className = 'fold'
      const cell = row.insertCell()
      cell.colSpan = 3
      cell.textContent = stopCount(i - start, 'unchanged ')
    } else {
      body.append(editRow(edits[i++]))
    }
  }
  return table
}

/** @param {readonly import('../engine.ts').NewLine[]} snapshots Oldest first. */
export function mountEditHistory(root, snapshots) {
  if (snapshots.length < 2) {
    root.replaceChildren(element('p', snapshots.length ? 'Make another edit to compare drafts.' : 'No draft history yet.'))
    return
  }
  const title = element('h2')
  const steps = element('div')
  steps.setAttribute('role', 'group')
  steps.setAttribute('aria-label', 'Compare adjacent steps')
  const header = element('header')
  header.append(title, steps)
  const summary = element('output')
  const toggle = button()
  const controls = element('div')
  controls.className = 'history-controls'
  controls.append(summary, toggle)
  const changes = element('div')
  const route = element('div')
  root.replaceChildren(header, changes, controls, route)

  let collapsed = false
  function show(step) {
    const before = snapshots[step - 1], after = snapshots[step]
    const { edits, lineChanges } = diffDrafts(before, after)
    for (const choice of steps.children) choice.setAttribute('aria-pressed', choice.dataset.step === String(step))
    const badge = element('span', after.short)
    badge.style.backgroundColor = after.color
    title.replaceChildren(badge, after.name)
    changes.replaceChildren(...lineChanges.map(lineChange))

    const kept = edits.filter(unchanged).length
    const inserted = edits.filter(e => e.kind === 'insert').length
    const deleted = edits.filter(e => e.kind === 'delete').length
    const updated = edits.length - kept - inserted - deleted
    summary.textContent = [
      inserted && `${inserted} inserted`, deleted && `${deleted} deleted`, updated && `${updated} updated`,
    ].filter(Boolean).join(' · ') || 'No stop changes'
    function render() {
      toggle.hidden = !kept
      toggle.textContent = `${collapsed ? 'Show' : 'Hide'} unchanged (${kept})`
      toggle.setAttribute('aria-expanded', !collapsed)
      route.replaceChildren(comparison(step, before, after, edits, collapsed))
    }
    toggle.onclick = () => {
      collapsed = !collapsed
      render()
    }
    render()
  }
  for (let step = 1; step < snapshots.length; step++) {
    const choice = button(`${step} → ${step + 1}`)
    choice.dataset.step = step
    choice.setAttribute('aria-label', `Compare steps ${step} and ${step + 1}`)
    choice.addEventListener('click', () => show(step))
    steps.append(choice)
  }
  show(1)
}
