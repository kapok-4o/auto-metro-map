import type { Locale } from './language.ts'
import type { Problem } from './network.ts'

export const omissions = {
  en: {
    title: 'Missing from the map', coverage: 'Stations labelled', names: 'Station names',
    termini: 'Terminal badges', walks: 'Walking transfers', line: 'Line', between: ' and ',
  },
  zh: {
    title: '图中未显示的内容', coverage: '已标注站名', names: '站名',
    termini: '终点牌', walks: '步行换乘', line: '线路', between: '与',
  },
  ja: {
    title: '路線図に表示されない項目', coverage: '駅名を表示した駅数', names: '駅名',
    termini: '終点の路線マーク', walks: '徒歩での乗り換え', line: '路線', between: 'と',
  },
  de: {
    title: 'Fehlt im Netzplan', coverage: 'Beschriftete Stationen', names: 'Stationsnamen',
    termini: 'Liniensymbole an Endstationen', walks: 'Fußwege zum Umsteigen', line: 'Linie', between: ' und ',
  },
  fr: {
    title: 'Éléments absents du plan', coverage: 'Stations nommées', names: 'Noms des stations',
    termini: 'Indices de ligne aux terminus', walks: 'Correspondances à pied', line: 'Ligne', between: ' et ',
  },
  es: {
    title: 'Elementos que faltan en el plano', coverage: 'Estaciones rotuladas', names: 'Nombres de estaciones',
    termini: 'Distintivos de línea en las terminales', walks: 'Transbordos a pie', line: 'Línea', between: ' y ',
  },
} satisfies Record<Locale, {
  title: string; coverage: string; names: string; termini: string; walks: string; line: string; between: string
}>

export const stationSearch = {
  en: {
    label: 'Search stations', placeholder: 'Station name or ID', empty: 'No matching stations',
    map: 'Press / to search stations. Ctrl+Enter starts or confirms a line.',
    browse: '↑ and ↓ to browse. Enter shows lines. Esc closes search.',
    add: '↑ and ↓ to browse. Enter adds a stop. Esc closes search.',
  },
  zh: {
    label: '搜索车站', placeholder: '站名、译名或编号', empty: '没有找到匹配的车站',
    map: '按 / 搜站，按 Ctrl+Enter 新建或确认线路。',
    browse: '按 ↑ ↓ 选择车站，回车查看换乘，Esc 关闭搜索。',
    add: '按 ↑ ↓ 选择车站，回车加站，Esc 关闭搜索。',
  },
  ja: {
    label: '駅を検索', placeholder: '駅名または駅番号', empty: '該当する駅がありません',
    map: '/ で駅を検索し、Ctrl+Enter で路線を作成または確定します。',
    browse: '↑ ↓ で駅を選び、Enter で乗り換えを表示します。Esc で検索を閉じます。',
    add: '↑ ↓ で駅を選び、Enter で駅を追加します。Esc で検索を閉じます。',
  },
  de: {
    label: 'Station suchen', placeholder: 'Stationsname oder ID', empty: 'Keine passende Station gefunden',
    map: 'Mit / eine Station suchen. Strg+Enter beginnt oder bestätigt eine Linie.',
    browse: 'Mit ↑ und ↓ auswählen, mit Enter Linien anzeigen, mit Esc die Suche schließen.',
    add: 'Mit ↑ und ↓ auswählen, mit Enter einen Halt hinzufügen, mit Esc die Suche schließen.',
  },
  fr: {
    label: 'Rechercher une station', placeholder: 'Nom ou identifiant', empty: 'Aucune station trouvée',
    map: 'Appuyez sur / pour rechercher une station. Ctrl+Entrée crée ou confirme une ligne.',
    browse: '↑ et ↓ pour choisir, Entrée pour voir les lignes, Échap pour fermer la recherche.',
    add: '↑ et ↓ pour choisir, Entrée pour ajouter un arrêt, Échap pour fermer la recherche.',
  },
  es: {
    label: 'Buscar estación', placeholder: 'Nombre o identificador', empty: 'No se encontraron estaciones',
    map: 'Pulsa / para buscar estaciones. Ctrl+Intro inicia o confirma una línea.',
    browse: 'Usa ↑ y ↓ para elegir, Intro para ver las líneas y Esc para cerrar la búsqueda.',
    add: 'Usa ↑ y ↓ para elegir, Intro para añadir una parada y Esc para cerrar la búsqueda.',
  },
} satisfies Record<Locale, {
  label: string; placeholder: string; empty: string; map: string; browse: string; add: string
}>

type Counted = Extract<Problem, { count: number }>['code']
type Special = 'hub' | 'split'
type Messages = Record<Counted, (count: number, field: string) => string> &
  Record<Exclude<Problem['code'], Counted | Special>, string | ((field: string) => string)>

// JSON errors carry a line and column, routing errors a pair of stop numbers.
function atPosition(generic: string, specific: (first: string, second: string) => string) {
  return (field: string) => {
    const pair = /^(\d+):(\d+)$/.exec(field)
    return pair ? specific(pair[1], pair[2]) : generic
  }
}

export const messages = {
  en: {
    json: atPosition('The file contains invalid JSON, so check the brackets, quotes and commas.',
      (line, column) => `Check the JSON syntax at line ${line}, column ${column}.`),
    object: field => `${field} must be an object.`,
    list: field => `${field} must be an array.`,
    string: field => `${field} must contain valid text.`,
    duplicate: field => `${field} repeats an earlier ID.`,
    coordinate: field => `${field} is not a valid coordinate.`,
    color: field => `${field} needs a six-digit colour such as #0077AA.`,
    mode: field => `${field} must be metro, rail, tram or monorail.`,
    water: field => `${field} is not valid river or water-area data.`,
    unknown: field => `${field} refers to a station missing from stations.`,
    pair: field => `${field} must contain two station IDs.`,
    empty: 'At least one route must connect two different stations.',
    read: 'The network could not be read as UTF-8 text.',
    engine: 'Reload the page to restart the map engine.',
    route: atPosition('No route here. Undo the last stop and try another point.',
      (from, to) => `No visible track fits between stops ${from} and ${to}. Try moving a stop.`),
    replay: field => `Line ${field} does not fit this layout. Your map and history are unchanged. Try a different paper size.`,
    missing_stations: (count, field) =>
      `${count} ${count === 1 ? 'station is' : 'stations are'} missing from the map.${field ? ` Start with ${field}.` : ''} ` +
      'Add the missing IDs to the paths of the lines that serve them, or remove unused entries from stations.',
    invalid_aspect_ratio: 'The paper ratio must be positive. Set Paper to “Fit to city”.',
    invalid_label_scales: 'Reset label_scales to [] to use the base size for all station names.',
    invalid_cut: 'Check the line, station and direction in cuts, or remove the invalid cut.',
    geometry: count => `The map has ${count} geometry ${count === 1 ? 'conflict' : 'conflicts'}. Adjust Centre magnification or reduce Base size.`,
    no_layout: 'No layout fits this network. Try changing Centre magnification or reducing Base size.',
    layout: 'The map engine could not place these stations.',
    export: 'The image could not be exported at this size.',
    single: 'Open one network file at a time.',
  },
  zh: {
    json: atPosition('JSON 格式有误，请检查括号、引号和逗号。',
      (line, column) => `请检查 JSON 第 ${line} 行第 ${column} 列附近的格式。`),
    object: field => `${field} 应该是一个对象。`,
    list: field => `${field} 应该是一个数组。`,
    string: field => `${field} 应该是有效的文本。`,
    duplicate: field => `${field} 的编号与前面的编号重复了。`,
    coordinate: field => `${field} 的坐标无效，请检查数值和范围。`,
    color: field => `${field} 应该是 #0077AA 这样的六位颜色值。`,
    mode: field => `${field} 只能是 metro、rail、tram 或 monorail。`,
    water: field => `${field} 的河流或水域数据无效。`,
    unknown: field => `${field} 引用的车站不在 stations 中。`,
    pair: field => `${field} 需要包含两个车站编号。`,
    empty: '至少要有一条线路连接两个不同的车站。',
    read: '无法将线网文件读取为 UTF-8 文本。',
    engine: '绘图程序无法运行，请刷新页面重试。',
    route: atPosition('这里无法布线。请撤销上一个站，换个位置。',
      (from, to) => `第 ${from} 站到第 ${to} 站之间画不出可见的轨道，请换个落站位置。`),
    replay: field => `当前版式放不下 ${field}。已保留原图和操作记录，请试试其他纸张尺寸。`,
    missing_stations: (count, field) =>
      `有 ${count} 座车站未能排入图中。${field ? `请先检查 ${field}。` : ''}把车站编号加入对应线路的 paths，或从 stations 中移除不用的车站。`,
    invalid_aspect_ratio: '纸张宽高比必须大于零。请把“纸张”改为“跟着城市走”。',
    invalid_label_scales: '站名字号设置无效。请把 label_scales 改为 []，让所有站名使用基准字号。',
    invalid_cut: '请检查 cuts 中的线路、截断车站和方向，或移除无效的截断设置。',
    geometry: count => `排图时发现 ${count} 处几何冲突。请调整“中心放大程度”或调小“基准字号”。`,
    no_layout: '当前设置下无法排出线路图。请调整“中心放大程度”或调小“基准字号”。',
    layout: '绘图程序无法为这些车站排出线路图。',
    export: '当前尺寸的图片无法导出，请尝试更小的倍率。',
    single: '请一次打开一个线网文件。',
  },
  ja: {
    json: atPosition('JSON の形式が正しくありません。括弧、引用符、カンマを確認してください。',
      (line, column) => `JSON の ${line} 行目、${column} 列目付近の構文を確認してください。`),
    object: field => `${field} にはオブジェクトを指定してください。`,
    list: field => `${field} には配列を指定してください。`,
    string: field => `${field} には有効な文字列を指定してください。`,
    duplicate: field => `${field} の ID はすでに使われています。`,
    coordinate: field => `${field} の座標が無効です。数値と範囲を確認してください。`,
    color: field => `${field} には #0077AA のように色を 6 桁の 16 進数で指定してください。`,
    mode: field => `${field} には metro、rail、tram、monorail のいずれかを指定してください。`,
    water: field => `${field} の河川または水域のデータが無効です。`,
    unknown: field => `${field} が参照する駅は stations にありません。`,
    pair: field => `${field} には駅の ID を 2 つ指定してください。`,
    empty: '異なる 2 駅を結ぶ経路が少なくとも 1 つ必要です。',
    read: '路線網のファイルを UTF-8 のテキストとして読み込めませんでした。',
    engine: '描画エンジンを再起動するにはページを再読み込みしてください。',
    route: atPosition('ここに経路を引けません。最後の駅を取り消して別の場所を試してください。',
      (from, to) => `${from} 番目と ${to} 番目の駅の間に見える線を引けません。駅の位置を変えてください。`),
    replay: field => `このレイアウトに ${field} を配置できません。路線図と操作履歴はそのままです。別の用紙サイズをお試しください。`,
    missing_stations: (count, field) =>
      `${count} 駅が路線図に表示されていません。${field ? `まず ${field} を確認してください。` : ''}` +
      '該当する路線の paths に駅の ID を追加するか、使わない駅を stations から削除してください。',
    invalid_aspect_ratio: '用紙の縦横比は正の値にしてください。「用紙」で「都市に合わせる」を選んでください。',
    invalid_label_scales: 'すべての駅名に基本文字サイズを使うには、label_scales を [] に戻してください。',
    invalid_cut: 'cuts の路線、駅、方向を確認するか、無効な切り取り設定を削除してください。',
    geometry: count => `配置の競合が ${count} 件あります。「中心部の拡大率」を調整するか「基本文字サイズ」を小さくしてください。`,
    no_layout: 'この路線網を配置できません。「中心部の拡大率」を調整するか「基本文字サイズ」を小さくしてください。',
    layout: '描画エンジンがこれらの駅を配置できませんでした。',
    export: 'このサイズでは画像を書き出せません。倍率を下げてください。',
    single: '路線網のファイルは 1 つずつ開いてください。',
  },
  de: {
    json: atPosition('Ungültiges JSON. Prüfen Sie Klammern, Anführungszeichen und Kommas.',
      (line, column) => `Prüfen Sie die JSON-Syntax in Zeile ${line}, Spalte ${column}.`),
    object: field => `${field} muss ein Objekt sein.`,
    list: field => `${field} muss ein Array sein.`,
    string: field => `${field} muss gültigen Text enthalten.`,
    duplicate: field => `Die ID in ${field} wurde bereits verwendet.`,
    coordinate: field => `${field} ist keine gültige Koordinate. Prüfen Sie Wert und Wertebereich.`,
    color: field => `${field} erfordert einen sechsstelligen Farbcode wie #0077AA.`,
    mode: field => `Für ${field} sind nur metro, rail, tram oder monorail zulässig.`,
    water: field => `${field} enthält ungültige Fluss- oder Gewässerdaten.`,
    unknown: field => `${field} verweist auf eine Station, die in stations fehlt.`,
    pair: field => `${field} muss zwei Stations-IDs enthalten.`,
    empty: 'Mindestens eine Strecke muss zwei verschiedene Stationen verbinden.',
    read: 'Die Netzdatei konnte nicht als UTF-8-Text gelesen werden.',
    engine: 'Laden Sie die Seite neu, um die Kartenerstellung neu zu starten.',
    route: atPosition('Hier ist keine Strecke möglich. Machen Sie den letzten Halt rückgängig und wählen Sie einen anderen Punkt.',
      (from, to) => `Zwischen den Halten ${from} und ${to} lässt sich keine sichtbare Strecke zeichnen. Verschieben Sie einen Halt.`),
    replay: field => `Die Linie ${field} passt nicht in dieses Layout. Plan und Verlauf bleiben unverändert. Bitte wählen Sie ein anderes Papierformat.`,
    missing_stations: (count, field) =>
      `Im Plan ${count === 1 ? 'fehlt 1 Station' : `fehlen ${count} Stationen`}.${field ? ` Prüfen Sie zuerst ${field}.` : ''} ` +
      'Ergänzen Sie die fehlenden IDs in paths der jeweiligen Linien oder entfernen Sie ungenutzte Einträge aus stations.',
    invalid_aspect_ratio: 'Das Seitenverhältnis muss positiv sein. Wählen Sie unter „Papierformat“ die Option „An Stadt anpassen“.',
    invalid_label_scales: 'Setzen Sie label_scales auf [] zurück, um für alle Stationsnamen die Grundschriftgröße zu verwenden.',
    invalid_cut: 'Prüfen Sie Linie, Station und Richtung in cuts oder entfernen Sie den ungültigen Eintrag.',
    geometry: count => `Der Plan enthält ${count} ${count === 1 ? 'geometrischen Konflikt' : 'geometrische Konflikte'}. Ändern Sie die Vergrößerung im Zentrum oder verringern Sie die Grundschriftgröße.`,
    no_layout: 'Für dieses Netz gibt es kein passendes Layout. Ändern Sie die Vergrößerung im Zentrum oder verringern Sie die Grundschriftgröße.',
    layout: 'Diese Stationen konnten nicht auf dem Plan platziert werden.',
    export: 'Das Bild lässt sich in dieser Größe nicht exportieren. Wählen Sie einen kleineren Faktor.',
    single: 'Öffnen Sie jeweils nur eine Netzdatei.',
  },
  fr: {
    json: atPosition('Le JSON est invalide. Vérifiez les parenthèses, les crochets, les accolades, les guillemets et les virgules.',
      (line, column) => `Vérifiez la syntaxe JSON à la ligne ${line}, colonne ${column}.`),
    object: field => `${field} doit être un objet.`,
    list: field => `${field} doit être un tableau.`,
    string: field => `${field} doit contenir du texte valide.`,
    duplicate: field => `L’identifiant de ${field} est déjà utilisé.`,
    coordinate: field => `${field} n’est pas une coordonnée valide. Vérifiez la valeur et les limites autorisées.`,
    color: field => `${field} doit contenir un code couleur à six chiffres comme #0077AA.`,
    mode: field => `Les valeurs possibles pour ${field} sont metro, rail, tram et monorail.`,
    water: field => `${field} contient des données de cours d’eau ou de plan d’eau invalides.`,
    unknown: field => `${field} fait référence à une station absente de stations.`,
    pair: field => `${field} doit contenir deux identifiants de station.`,
    empty: 'Au moins un trajet doit relier deux stations distinctes.',
    read: 'Impossible de lire le fichier du réseau en texte UTF-8.',
    engine: 'Rechargez la page pour redémarrer le moteur de tracé.',
    route: atPosition('Aucun tracé possible ici. Annulez le dernier arrêt et essayez un autre emplacement.',
      (from, to) => `Impossible de tracer une voie visible entre les arrêts ${from} et ${to}. Essayez de déplacer un arrêt.`),
    replay: field => `La ligne ${field} ne tient pas dans cette mise en page. Le plan et l’historique sont conservés. Essayez un autre format de papier.`,
    missing_stations: (count, field) =>
      `${count} ${count > 1 ? 'stations manquent' : 'station manque'} sur le plan.${field ? ` Vérifiez d’abord ${field}.` : ''} ` +
      'Ajoutez les identifiants manquants à paths pour les lignes concernées ou supprimez les entrées inutilisées de stations.',
    invalid_aspect_ratio: 'Le rapport largeur/hauteur doit être positif. Dans « Format du papier », choisissez « Adapter à la ville ».',
    invalid_label_scales: 'Rétablissez la valeur [] de label_scales pour appliquer la taille de base à tous les noms de stations.',
    invalid_cut: 'Vérifiez la ligne, la station et le sens dans cuts ou supprimez la coupure invalide.',
    geometry: count => `Le plan présente ${count} ${count > 1 ? 'conflits géométriques' : 'conflit géométrique'}. Ajustez l’agrandissement du centre ou réduisez la taille de base.`,
    no_layout: 'Impossible de tracer ce réseau. Ajustez l’agrandissement du centre ou réduisez la taille de base.',
    layout: 'Le moteur de tracé n’a pas pu placer ces stations.',
    export: 'Impossible d’exporter l’image à cette taille. Réduisez l’échelle.',
    single: 'Ouvrez un seul fichier de réseau à la fois.',
  },
  es: {
    json: atPosition('El JSON no es válido. Revisa las llaves, los corchetes, las comillas y las comas.',
      (line, column) => `Revisa la sintaxis del JSON en la línea ${line}, columna ${column}.`),
    object: field => `${field} debe ser un objeto.`,
    list: field => `${field} debe ser una matriz.`,
    string: field => `${field} debe contener texto válido.`,
    duplicate: field => `El identificador de ${field} ya está en uso.`,
    coordinate: field => `${field} no es una coordenada válida. Revisa el valor y los límites permitidos.`,
    color: field => `${field} debe contener un código de color de seis dígitos como #0077AA.`,
    mode: field => `Los valores permitidos para ${field} son metro, rail, tram y monorail.`,
    water: field => `${field} contiene datos no válidos de ríos o masas de agua.`,
    unknown: field => `${field} hace referencia a una estación que no figura en stations.`,
    pair: field => `${field} debe contener dos identificadores de estación.`,
    empty: 'Al menos un recorrido debe conectar dos estaciones distintas.',
    read: 'No se pudo leer el archivo de la red como texto UTF-8.',
    engine: 'Recarga la página para reiniciar el motor de dibujo.',
    route: atPosition('No hay un trazado posible aquí. Deshaz la última parada y prueba en otro punto.',
      (from, to) => `No se puede dibujar una vía visible entre las paradas ${from} y ${to}. Prueba a mover una parada.`),
    replay: field => `La línea ${field} no cabe en este diseño. El plano y el historial se mantienen. Prueba otro formato de papel.`,
    missing_stations: (count, field) =>
      `${count === 1 ? 'Falta 1 estación' : `Faltan ${count} estaciones`} en el plano.${field ? ` Revisa primero ${field}.` : ''} ` +
      'Añade los identificadores que faltan a paths en las líneas correspondientes o elimina las entradas sin usar de stations.',
    invalid_aspect_ratio: 'La proporción del papel debe ser positiva. En «Papel», elige «Ajustar a la ciudad».',
    invalid_label_scales: 'Restablece label_scales a [] para usar el tamaño base en todos los nombres de estaciones.',
    invalid_cut: 'Revisa la línea, la estación y la dirección en cuts o elimina el corte no válido.',
    geometry: count => `El plano tiene ${count} ${count === 1 ? 'conflicto geométrico' : 'conflictos geométricos'}. Ajusta la ampliación del centro o reduce el tamaño base.`,
    no_layout: 'No se puede trazar esta red. Ajusta la ampliación del centro o reduce el tamaño base.',
    layout: 'El motor de dibujo no pudo colocar estas estaciones.',
    export: 'No se pudo exportar la imagen con este tamaño. Reduce la escala.',
    single: 'Abre un solo archivo de red a la vez.',
  },
} satisfies Record<Locale, Messages>
