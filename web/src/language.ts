import type { Station } from './network.ts'

export const locales = {
  en: 'English', zh: '中文', ja: '日本語', de: 'Deutsch', fr: 'Français', es: 'Español',
}
export type Locale = keyof typeof locales

export function chooseLocale(preferences: readonly string[]): Locale {
  for (const tag of preferences) {
    const locale = tag.trim().toLowerCase().split(/[-_]/, 1)[0]
    if (Object.hasOwn(locales, locale)) return locale as Locale
  }
  return 'en'
}

export function stationLanguages(stations: Station[]) {
  const codes = new Set<string>()
  for (const station of stations) {
    for (const code of Object.keys(station.names ?? {})) if (code.trim()) codes.add(code)
  }
  return [...codes].sort()
}

export function languageName(code: string, locale: Locale) {
  try {
    return new Intl.DisplayNames([locale], { type: 'language' }).of(code) || code
  } catch {
    return code
  }
}

const cities: Record<string, Record<Locale, string>> = {
  berlin: { en: 'Berlin', zh: '柏林', ja: 'ベルリン', de: 'Berlin', fr: 'Berlin', es: 'Berlín' },
  chengdu: { en: 'Chengdu', zh: '成都', ja: '成都', de: 'Chengdu', fr: 'Chengdu', es: 'Chengdú' },
  london: { en: 'London', zh: '伦敦', ja: 'ロンドン', de: 'London', fr: 'Londres', es: 'Londres' },
  paris: { en: 'Paris', zh: '巴黎', ja: 'パリ', de: 'Paris', fr: 'Paris', es: 'París' },
  tokyo: { en: 'Tokyo', zh: '东京', ja: '東京', de: 'Tokio', fr: 'Tokyo', es: 'Tokio' },
  vienna: { en: 'Vienna', zh: '维也纳', ja: 'ウィーン', de: 'Wien', fr: 'Vienne', es: 'Viena' },
  tiny: { en: 'Tiny', zh: '小型示例', ja: '小さな例', de: 'Kleines Beispiel', fr: 'Petit exemple', es: 'Ejemplo pequeño' },
}

export function cityName(id: string, locale: Locale) {
  if (Object.hasOwn(cities, id)) return cities[id][locale]
  return id.charAt(0).toUpperCase() + id.slice(1)
}
