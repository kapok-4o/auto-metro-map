import type { Station } from './network.ts'

export type Locale = 'en' | 'zh'

export function chooseLocale(preferences: readonly string[]): Locale {
  for (const tag of preferences) {
    const locale = tag.toLowerCase().split(/[-_]/)[0]
    if (locale === 'zh' || locale === 'en') return locale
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

const cities: Record<string, string> = {
  berlin: '柏林', chengdu: '成都', guangzhou: '广州', london: '伦敦',
  newyork: '纽约', paris: '巴黎', tokyo: '东京', vienna: '维也纳', tiny: '小型示例',
}

export function cityName(id: string, locale: Locale) {
  if (locale === 'zh' && Object.hasOwn(cities, id)) return cities[id]
  if (id === 'newyork') return 'New York'
  return id === 'tiny' ? 'Tiny' : id.charAt(0).toUpperCase() + id.slice(1)
}
