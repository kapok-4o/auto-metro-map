import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readdirSync } from 'node:fs'
import { copy, explain, setDocumentLocale } from '../src/copy.ts'
import { chooseLocale, cityName, locales } from '../src/language.ts'
import { messages } from '../src/locales.ts'

const languages = ['en', 'zh', 'ja', 'de', 'fr', 'es']
const keys = object => Object.keys(object).sort()

function checkText(key, render, ...args) {
  const english = render('en')
  const chinese = render('zh')
  for (const locale of languages) {
    const text = render(locale)
    const label = `${locale}.${key}`
    assert.equal(typeof text, 'string', label)
    assert.ok(text.trim(), label)
    assert.doesNotMatch(text, /undefined|null|NaN|\[object Object\]|\{.*?\}/, label)
    if (locale !== 'en') assert.notEqual(text, english, label)
    // Japanese and Chinese use the same word for a square.
    if (label === 'ja.paperSizes.square') assert.equal(text, '正方形')
    else if (locale !== 'zh') assert.notEqual(text, chinese, label)
    for (const arg of args) assert.ok(text.includes(arg), `${label} missing ${arg}`)
  }
}

test('switching interface languages updates the document and the current error', () => {
  assert.deepEqual(locales, { en: 'English', zh: '中文', ja: '日本語', de: 'Deutsch', fr: 'Français', es: 'Español' })
  assert.deepEqual(keys(copy), keys(locales))
  assert.deepEqual(keys(messages), keys(locales))
  const doc = { documentElement: {} }
  const problem = { code: 'json', field: '23:47' }
  const errors = new Set()
  for (const locale of [...languages, 'en']) {
    const selected = chooseLocale(['pt-BR', locale.toUpperCase() + '-XX', 'zh'])
    assert.equal(selected, locale)
    setDocumentLocale(doc, selected)
    assert.equal(doc.documentElement.lang, locale)
    assert.equal(doc.title, copy[locale].title)
    errors.add(explain(problem, selected))
  }
  assert.equal(errors.size, languages.length)
})

test('all example cities have names, including local spellings and the small example', () => {
  const cities = readdirSync(new URL('../../examples/', import.meta.url)).filter(file => file.endsWith('.json'))
  for (const file of cities) {
    const id = file.slice(0, -5)
    for (const locale of languages) assert.ok(cityName(id, locale).trim(), locale + '.' + id)
    assert.notEqual(cityName(id, 'zh'), cityName(id, 'en'), id)
  }
  assert.deepEqual(languages.map(locale => cityName('vienna', locale)),
    ['Vienna', '维也纳', 'ウィーン', 'Wien', 'Vienne', 'Viena'])
  assert.deepEqual(languages.map(locale => cityName('london', locale)),
    ['London', '伦敦', 'ロンドン', 'London', 'Londres', 'Londres'])
  assert.equal(new Set(languages.map(locale => cityName('tiny', locale))).size, languages.length)
  assert.equal(cityName('other', 'fr'), 'Other')
})

test('every interface key is translated, including all paper sizes and formatter arguments', () => {
  for (const locale of languages) {
    assert.deepEqual(keys(copy[locale]), keys(copy.en))
    assert.deepEqual(keys(copy[locale].paperSizes), keys(copy.en.paperSizes))
  }
  for (const [key, value] of Object.entries(copy.en)) {
    if (key === 'paperSizes') {
      for (const size of keys(value)) checkText('paperSizes.' + size, l => copy[l].paperSizes[size])
    } else if (key === 'paperFit') {
      checkText(key, l => copy[l].paperFit(0.72, 1.077).replaceAll(',', '.'), '0.72', '1.08')
    } else if (key === 'counts') {
      checkText(key, l => copy[l].counts(13, 47), '13', '47')
    } else if (key === 'preview') {
      for (let level = 0; level <= 5; ++level) {
        checkText(key, l => copy[l].preview(level, level === 5), String(level))
      }
    } else if (typeof value === 'function') {
      checkText(key, l => copy[l][key](37), '37')
    } else {
      checkText(key, l => copy[l][key])
    }
  }
  for (const locale of languages) {
    const { preview, hint } = copy[locale]
    const details = Array.from({ length: 6 }, (_, i) => preview(i, false).replace(String(i), '#'))
    assert.equal(new Set(details).size, 6, locale)
    assert.equal(preview(5, false), preview(5, true))
    assert.equal(preview(2, true).replace('2', '#'), details[5])
    assert.match(hint, /0/)
  }
})

test('stops, lines, stations and counted errors agree with their own quantities', () => {
  for (const [locale, stop, stops, line, lines, station, stations, conflict, conflicts] of [
    ['en', 'stop', 'stops', 'line', 'lines', 'station', 'stations', 'geometry conflict', 'geometry conflicts'],
    ['de', 'Halt', 'Halte', 'Linie', 'Linien', 'Station', 'Stationen', 'geometrischen Konflikt', 'geometrische Konflikte'],
    ['fr', 'arrêt', 'arrêts', 'ligne', 'lignes', 'station', 'stations', 'conflit géométrique', 'conflits géométriques'],
    ['es', 'parada', 'paradas', 'línea', 'líneas', 'estación', 'estaciones', 'conflicto geométrico', 'conflictos geométricos'],
  ]) {
    const t = copy[locale]
    assert.equal(t.stops(0), '0 ' + (locale === 'fr' ? stop : stops))
    assert.equal(t.stops(1), '1 ' + stop)
    assert.equal(t.stops(2), '2 ' + stops)
    assert.equal(t.counts(1, 2), `1 ${line} · 2 ${stations}`)
    assert.equal(t.counts(2, 1), `2 ${lines} · 1 ${station}`)
    for (const [count, noun, issue] of [[1, station, conflict], [2, stations, conflicts]]) {
      const error = code => explain({ code, count, field: '' }, locale)
      assert.match(error('missing_stations'), new RegExp(`${count} ${noun}[ .]`))
      assert.ok(error('geometry').includes(`${count} ${issue}.`))
    }
  }
})

test('every error code has specific, localized advice and preserves its parameters', () => {
  const fields = ['object', 'list', 'string', 'duplicate', 'coordinate', 'color', 'mode', 'water', 'unknown', 'pair', 'replay']
  const positions = ['json', 'route']
  const counts = ['missing_stations', 'geometry']
  const plain = ['empty', 'read', 'engine', 'layout', 'export', 'single', 'invalid_aspect_ratio',
    'invalid_label_scales', 'invalid_cut', 'no_layout']
  const codes = [...fields, ...positions, ...counts, ...plain].sort()
  for (const locale of languages) {
    assert.deepEqual(keys(messages[locale]), codes)
    const error = code => explain({ code, field: '' }, locale)
    assert.equal(new Set(codes.map(code => explain({ code, count: 1, field: '' }, locale))).size, codes.length)
    for (const code of ['constructor', '__proto__', 'other']) {
      assert.equal(explain({ code, field: 'private' }, locale), error('layout'))
    }
    for (const code of positions) assert.equal(explain({ code, field: 'private' }, locale), error(code))
    assert.ok(error('invalid_aspect_ratio').includes(copy[locale].paperSizes.city))
  }
  for (const code of fields) checkText(code, l => explain({ code, field: 'field[37]' }, l), 'field[37]')
  for (const code of [...plain, ...positions]) checkText(code, l => explain({ code, field: '' }, l))
  for (const code of positions) checkText(code, l => explain({ code, field: '23:47' }, l), '23', '47')
  for (const count of [1, 37]) {
    checkText('geometry', l => explain({ code: 'geometry', field: '', count }, l), String(count))
    for (const field of ['', 'stations[19]']) {
      checkText('missing_stations', l => explain({ code: 'missing_stations', field, count }, l),
        String(count), field, 'paths', 'stations')
    }
  }
})
