import type { Locale } from './language.ts'
import { messages } from './locales.ts'
import type { Problem } from './network.ts'

function preview(format: (level: number, detail: string) => string,
  details: [string, string, string, string, string, string]) {
  return (level: number, compromised: boolean) => format(level, compromised ? details[5] : details[level] ?? details[5])
}

function paperFit(locale: Locale, format: (target: string, actual: string) => string) {
  const number = new Intl.NumberFormat(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2 })
  return (target: number, actual: number) => format(number.format(target), number.format(actual))
}

const en = {
  geo: 'Geography', diagram: 'Diagram', add: 'Add a line', undo: 'Undo', redo: 'Redo', cancel: 'Cancel', done: 'Confirm',
  preview: preview((level, detail) => `Level ${level} preview ${detail}.`, [
    'uses the standard limits', 'allows a longer route or a nearby stop', 'uses tighter spacing',
    'uses even tighter spacing', 'allows new stops to shift', 'may overlap existing lines, stations or names',
  ]),
  draw: 'Tap stations or empty space in order.', code: 'Code', data: 'City examples', contributors: 'OpenStreetMap contributors',
  stops: (n: number) => n + (n === 1 ? ' stop' : ' stops'),
  newLine: (n: number) => 'Line N' + n, newStop: (n: number) => 'Stop ' + n,
  title: 'auto-metro-map', city: 'City', open: 'Open JSON', drop: 'Drop a network JSON file here.',
  options: 'Map settings', names: 'Station names', original: 'Original names',
  paper: 'Paper', paperSizes: { city: 'Fit to city', poster: 'Portrait poster', phone: 'Phone', square: 'Square', landscape: 'Landscape' },
  paperFit: paperFit('en', (target, actual) => `Requested ${target}:1. Actual ${actual}:1.`),
  stopMarker: 'Station symbol', tick: 'Ticks', dot: 'Dots',
  style: 'Map style', transit: 'Transit', classic: 'Classic', bilingual: 'Chinese + English',
  size: 'Base size', spread: 'Centre magnification', light: 'Light', dark: 'Dark', theme: 'Appearance',
  save: 'Export', scale: 'PNG scale', fitPng: 'Fit to size limit', sizeLimit: 'This scale exceeds the PNG size limit.', language: 'Interface language', close: 'Close',
  loading: 'Drawing the map…', map: 'Metro map', fit: 'Fit to screen', plus: 'Zoom in', minus: 'Zoom out',
  hint: 'Drag or use the arrow keys to pan. Pinch, scroll or use + and − to zoom. Double-click or press 0 to reset.',
  counts: (lines: number, stations: number) => `${lines} ${lines === 1 ? 'line' : 'lines'} · ${stations} ${stations === 1 ? 'station' : 'stations'}`,
}

export const copy = {
  en,
  zh: {
    geo: '真实位置', diagram: '线路图', add: '加一条线', undo: '撤销', redo: '重做', cancel: '取消', done: '确认',
    preview: preview((level, detail) => `第 ${level} 级预览，${detail}。`, [
      '符合常规限制', '允许绕行或就近落站', '放宽了间距限制', '进一步放宽了间距限制',
      '允许移动新站', '可能压住原有线路、车站或站名',
    ]),
    draw: '按顺序点车站或空白处。', code: '源代码', data: '示例城市数据', contributors: 'OpenStreetMap 贡献者',
    stops: (n: number) => n + ' 站',
    newLine: (n: number) => 'N' + n + ' 线', newStop: (n: number) => '新站 ' + n,
    title: '地铁线路图', city: '城市', open: '打开 JSON', drop: '请把线网 JSON 文件拖到这里。',
    options: '地图设置', names: '站名语言', original: '原始站名',
    paper: '纸张', paperSizes: { city: '跟着城市走', poster: '竖版海报', phone: '手机', square: '正方形', landscape: '横版' },
    paperFit: paperFit('zh', (target, actual) => `目标 ${target}∶1，实际 ${actual}∶1。`),
    stopMarker: '车站符号', tick: '短线', dot: '圆点',
    style: '画法', transit: '线网图', classic: '经典', bilingual: '中文 + English',
    size: '基准字号', spread: '中心放大程度', light: '浅色', dark: '深色', theme: '外观',
    save: '导出', scale: 'PNG 倍率', fitPng: '缩到允许的尺寸', sizeLimit: '此倍率超过 PNG 尺寸上限。', language: '界面语言', close: '关闭',
    loading: '正在绘制线路图…', map: '地铁线路图', fit: '显示全图', plus: '放大', minus: '缩小',
    hint: '拖动或使用方向键平移，双指、滚轮或加减键缩放，双击或按 0 复位。',
    counts: (lines: number, stations: number) => `${lines} 条线路 · ${stations} 座车站`,
  },
  ja: {
    geo: '地理表示', diagram: '路線図', add: '路線を追加', undo: '元に戻す', redo: 'やり直す', cancel: 'キャンセル', done: '確定',
    preview: preview((level, detail) => `レベル ${level} のプレビューでは、${detail}。`, [
      '標準の制約を適用します', '迂回や近くへの駅の配置を許可します', '間隔を狭めます',
      '間隔をさらに狭めます', '新しい駅の位置を調整できます', '既存の路線、駅、駅名と重なる場合があります',
    ]),
    draw: '駅や空白の部分を順番にタップしてください。', code: 'ソースコード', data: '都市のサンプルデータ',
    contributors: 'OpenStreetMap の貢献者', stops: n => `${n} 駅`,
    newLine: n => `N${n} 線`, newStop: n => `新駅 ${n}`,
    title: '地下鉄路線図', city: '都市', open: 'JSON を開く', drop: '路線網の JSON ファイルをここにドロップしてください。',
    options: '地図の設定', names: '駅名の言語', original: '元の駅名',
    paper: '用紙', paperSizes: { city: '都市に合わせる', poster: '縦長ポスター', phone: 'スマートフォン', square: '正方形', landscape: '横長' },
    paperFit: paperFit('ja', (target, actual) => `指定した比率は ${target}:1、実際の比率は ${actual}:1 です。`),
    stopMarker: '駅記号', tick: '短線', dot: '丸印',
    style: '地図のスタイル', transit: '路線網', classic: 'クラシック', bilingual: '中国語 + 英語',
    size: '基本文字サイズ', spread: '中心部の拡大率', light: 'ライト', dark: 'ダーク', theme: '外観',
    save: '書き出し', scale: 'PNG の倍率', fitPng: '上限に合わせる', sizeLimit: 'この倍率では PNG のサイズ上限を超えます。',
    language: '表示言語', close: '閉じる', loading: '路線図を描画中…', map: '地下鉄路線図',
    fit: '全体を表示', plus: '拡大', minus: '縮小',
    hint: 'ドラッグまたは矢印キーで移動します。ピンチ、スクロール、または + と − キーで拡大・縮小します。ダブルクリックまたは 0 キーで元の表示に戻ります。',
    counts: (lines, stations) => `${lines} 路線 · ${stations} 駅`,
  },
  de: {
    geo: 'Karte', diagram: 'Netzplan', add: 'Linie hinzufügen', undo: 'Rückgängig', redo: 'Wiederholen', cancel: 'Abbrechen', done: 'Bestätigen',
    preview: preview((level, detail) => `Vorschau der Stufe ${level} – ${detail}.`, [
      'Es gelten die üblichen Grenzen', 'Umwege oder Halte in der Nähe sind möglich', 'Die Abstände sind kleiner',
      'Die Abstände sind noch kleiner', 'Neue Halte können sich verschieben',
      'Überschneidungen mit bestehenden Linien, Stationen oder Namen sind möglich',
    ]),
    draw: 'Der Reihe nach auf Stationen oder freie Flächen tippen.', code: 'Quellcode', data: 'Beispielnetze',
    contributors: 'OpenStreetMap-Mitwirkende', stops: n => `${n} ${n === 1 ? 'Halt' : 'Halte'}`,
    newLine: n => `Linie N${n}`, newStop: n => `Halt ${n}`,
    title: 'U-Bahn-Netzplan', city: 'Stadt', open: 'JSON öffnen', drop: 'JSON-Datei mit dem Liniennetz hier ablegen.',
    options: 'Karteneinstellungen', names: 'Stationsnamen', original: 'Originalnamen',
    paper: 'Papierformat', paperSizes: { city: 'An Stadt anpassen', poster: 'Poster im Hochformat', phone: 'Smartphone', square: 'Quadrat', landscape: 'Querformat' },
    paperFit: paperFit('de', (target, actual) => `Gewünscht ${target}:1. Tatsächlich ${actual}:1.`),
    stopMarker: 'Stationssymbol', tick: 'Striche', dot: 'Punkte',
    style: 'Kartenstil', transit: 'Liniennetz', classic: 'Klassisch', bilingual: 'Chinesisch + Englisch',
    size: 'Grundschriftgröße', spread: 'Vergrößerung im Zentrum', light: 'Hell', dark: 'Dunkel', theme: 'Darstellung',
    save: 'Exportieren', scale: 'PNG-Faktor', fitPng: 'An Größenlimit anpassen', sizeLimit: 'Dieser Faktor überschreitet das PNG-Größenlimit.',
    language: 'Sprache der Oberfläche', close: 'Schließen', loading: 'Netzplan wird gezeichnet…', map: 'U-Bahn-Netzplan',
    fit: 'Alles anzeigen', plus: 'Vergrößern', minus: 'Verkleinern',
    hint: 'Zum Verschieben ziehen oder die Pfeiltasten verwenden. Mit zwei Fingern, dem Mausrad oder + und − zoomen. Zum Zurücksetzen doppelklicken oder 0 drücken.',
    counts: (lines, stations) => `${lines} ${lines === 1 ? 'Linie' : 'Linien'} · ${stations} ${stations === 1 ? 'Station' : 'Stationen'}`,
  },
  fr: {
    geo: 'Carte', diagram: 'Plan', add: 'Ajouter une ligne', undo: 'Annuler', redo: 'Rétablir', cancel: 'Abandonner', done: 'Confirmer',
    preview: preview((level, detail) => `Aperçu de niveau ${level} – ${detail}.`, [
      'Les limites habituelles s’appliquent', 'Un détour ou un arrêt à proximité est possible', 'L’espacement est réduit',
      'L’espacement est encore plus réduit', 'Les nouveaux arrêts peuvent être déplacés',
      'Des chevauchements avec des lignes, des stations ou des noms existants sont possibles',
    ]),
    draw: 'Touchez les stations ou les espaces libres dans l’ordre.', code: 'Code source', data: 'Exemples de réseaux',
    contributors: 'les contributeurs d’OpenStreetMap', stops: n => `${n} ${n > 1 ? 'arrêts' : 'arrêt'}`,
    newLine: n => `Ligne N${n}`, newStop: n => `Arrêt ${n}`,
    title: 'Plan du métro', city: 'Ville', open: 'Ouvrir un JSON', drop: 'Déposez ici le fichier JSON du réseau.',
    options: 'Réglages du plan', names: 'Noms des stations', original: 'Noms d’origine',
    paper: 'Format du papier', paperSizes: { city: 'Adapter à la ville', poster: 'Affiche verticale', phone: 'Téléphone', square: 'Carré', landscape: 'Paysage' },
    paperFit: paperFit('fr', (target, actual) => `Rapport demandé ${target}:1. Rapport obtenu ${actual}:1.`),
    stopMarker: 'Symbole des stations', tick: 'Traits', dot: 'Points',
    style: 'Style du plan', transit: 'Réseau', classic: 'Classique', bilingual: 'Chinois + anglais',
    size: 'Taille de base', spread: 'Agrandissement du centre', light: 'Clair', dark: 'Sombre', theme: 'Apparence',
    save: 'Exporter', scale: 'Échelle PNG', fitPng: 'Adapter à la taille maximale', sizeLimit: 'Cette échelle dépasse la taille maximale du PNG.',
    language: 'Langue de l’interface', close: 'Fermer', loading: 'Tracé du plan…', map: 'Plan du métro',
    fit: 'Afficher tout le plan', plus: 'Zoom avant', minus: 'Zoom arrière',
    hint: 'Faites glisser le plan ou utilisez les flèches pour le déplacer. Pincez l’écran, faites défiler ou utilisez + et − pour zoomer. Double-cliquez ou appuyez sur 0 pour réinitialiser la vue.',
    counts: (lines, stations) => `${lines} ${lines > 1 ? 'lignes' : 'ligne'} · ${stations} ${stations > 1 ? 'stations' : 'station'}`,
  },
  es: {
    geo: 'Mapa', diagram: 'Plano', add: 'Añadir línea', undo: 'Deshacer', redo: 'Rehacer', cancel: 'Cancelar', done: 'Confirmar',
    preview: preview((level, detail) => `Vista previa de nivel ${level} – ${detail}.`, [
      'Se aplican los límites habituales', 'Se permite un desvío o una parada cercana', 'Se reduce la separación',
      'Se reduce aún más la separación', 'Las paradas nuevas pueden desplazarse',
      'Puede haber solapamientos con líneas, estaciones o nombres existentes',
    ]),
    draw: 'Toca las estaciones o los espacios vacíos en orden.', code: 'Código fuente', data: 'Redes de ejemplo',
    contributors: 'colaboradores de OpenStreetMap', stops: n => `${n} ${n === 1 ? 'parada' : 'paradas'}`,
    newLine: n => `Línea N${n}`, newStop: n => `Parada ${n}`,
    title: 'Plano del metro', city: 'Ciudad', open: 'Abrir JSON', drop: 'Suelta aquí el archivo JSON de la red.',
    options: 'Ajustes del plano', names: 'Nombres de estaciones', original: 'Nombres originales',
    paper: 'Papel', paperSizes: { city: 'Ajustar a la ciudad', poster: 'Póster vertical', phone: 'Teléfono', square: 'Cuadrado', landscape: 'Horizontal' },
    paperFit: paperFit('es', (target, actual) => `Proporción solicitada ${target}:1. Proporción real ${actual}:1.`),
    stopMarker: 'Símbolo de estación', tick: 'Rayas', dot: 'Puntos',
    style: 'Estilo del plano', transit: 'Red de transporte', classic: 'Clásico', bilingual: 'Chino + inglés',
    size: 'Tamaño base', spread: 'Ampliación del centro', light: 'Claro', dark: 'Oscuro', theme: 'Apariencia',
    save: 'Exportar', scale: 'Escala PNG', fitPng: 'Ajustar al límite de tamaño', sizeLimit: 'Esta escala supera el tamaño máximo del PNG.',
    language: 'Idioma de la interfaz', close: 'Cerrar', loading: 'Dibujando el plano…', map: 'Plano del metro',
    fit: 'Ajustar a la pantalla', plus: 'Acercar', minus: 'Alejar',
    hint: 'Arrastra o usa las flechas para desplazarte. Pellizca la pantalla, gira la rueda o usa + y − para cambiar el zoom. Haz doble clic o pulsa 0 para restablecer la vista.',
    counts: (lines, stations) => `${lines} ${lines === 1 ? 'línea' : 'líneas'} · ${stations} ${stations === 1 ? 'estación' : 'estaciones'}`,
  },
} satisfies Record<Locale, typeof en>

export function setDocumentLocale(doc: Pick<Document, 'title' | 'documentElement'>, locale: Locale) {
  doc.title = copy[locale].title
  doc.documentElement.lang = locale
}

export function explain(problem: Problem, locale: Locale) {
  if (problem.code === 'hub') {
    const directions = typeof problem.directions === 'number' && Number.isSafeInteger(problem.directions) && problem.directions > 0
      ? problem.directions : '?'
    const messages: Record<Locale, string> = {
      en: `Cannot place station ${problem.field} with ${directions} directions.`,
      zh: `车站 ${problem.field} 接出 ${directions} 个方向，无法排下所有站内连杆。`,
      ja: `駅 ${problem.field} には ${directions} 方向の接続を配置できません。`,
      de: `Station ${problem.field} kann nicht mit ${directions} Richtungen platziert werden.`,
      fr: `Impossible de placer la station ${problem.field} avec ${directions} directions.`,
      es: `No se puede colocar la estación ${problem.field} con ${directions} direcciones.`,
    }
    return messages[locale]
  }
  if (problem.code === 'split') {
    const messages: Record<Locale, string> = {
      en: 'This map contains a station with several markers. Add the line to the network file and reopen it.',
      zh: '这张图里有拆成多个圈的车站，暂不支持直接加线。请在线网文件里添加线路后重新打开。',
      ja: 'この路線図には複数のマーカーに分けた駅があります。路線をネットワークファイルに追加して、もう一度開いてください。',
      de: 'Dieser Plan enthält eine Station mit mehreren Markierungen. Fügen Sie die Linie in der Netzdatei hinzu und öffnen Sie sie erneut.',
      fr: 'Ce plan contient une station répartie sur plusieurs marqueurs. Ajoutez la ligne au fichier du réseau et ouvrez-le à nouveau.',
      es: 'Este plano contiene una estación con varios marcadores. Añade la línea al archivo de red y vuelve a abrirlo.',
    }
    return messages[locale]
  }
  const errors = messages[locale]
  const { code, field = '' } = problem
  if (!Object.hasOwn(errors, code)) return errors.layout
  if (code === 'missing_stations' || code === 'geometry') {
    return problem.count == null ? errors.layout : errors[code](problem.count, field)
  }
  const message = errors[code]
  return typeof message === 'string' ? message : message(field)
}
