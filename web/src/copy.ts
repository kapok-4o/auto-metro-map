import type { Locale } from './language.ts'
import type { Problem } from './network.ts'

export const copy = {
  en: {
    geo: 'Geography', diagram: 'Diagram', add: 'Add a line', undo: 'Undo', cancel: 'Cancel', done: 'Confirm',
    preview: (level: number, compromised: boolean) => compromised
      ? `Level ${level} preview may overlap existing lines, stations or names.`
      : `Level ${level} preview ${['uses the standard limits', 'allows a longer route or a nearby stop',
        'uses tighter spacing', 'uses tighter spacing', 'allows stops to shift'][level]}.`,
    draw: 'Tap stations or empty space in order.', code: 'Code', data: 'City examples', stops: (n: number) => n + (n === 1 ? ' stop' : ' stops'),
    newLine: (n: number) => 'Line N' + n, newStop: (n: number) => 'Stop ' + n,
    title: 'auto-metro-map', city: 'City', open: 'Open JSON', drop: 'Drop a network JSON file here.',
    options: 'Map settings', names: 'Station names', original: 'Original names',
    paper: 'Paper', paperSizes: { city: 'Fit to city', poster: 'Portrait poster', phone: 'Phone', square: 'Square', landscape: 'Landscape' },
    paperFit: (target: number, actual: number) => `Requested ${target.toFixed(2)}:1. Actual ${actual.toFixed(2)}:1.`,
    style: 'Map style', transit: 'Transit', classic: 'Classic', bilingual: 'Chinese + English',
    size: 'Base size', spread: 'Centre magnification', light: 'Light', dark: 'Dark', theme: 'Appearance',
    save: 'Export', scale: 'PNG scale', fitPng: 'Fit to size limit', sizeLimit: 'This scale exceeds the PNG size limit.', language: 'Interface language', close: 'Close',
    loading: 'Drawing the map…', map: 'Metro map', fit: 'Fit to screen', plus: 'Zoom in', minus: 'Zoom out',
    hint: 'Drag or use the arrow keys to pan. Pinch, scroll or use + and − to zoom. Double-click or press 0 to reset.',
    counts: (lines: number, stations: number) => `${lines} ${lines === 1 ? 'line' : 'lines'} · ${stations} stations`,
  },
  zh: {
    geo: '真实位置', diagram: '线路图', add: '加一条线', undo: '撤销', cancel: '取消', done: '确认',
    preview: (level: number, compromised: boolean) => compromised
      ? `第 ${level} 级预览，可能压住原有线路、车站或站名。`
      : `第 ${level} 级预览，${['符合常规限制', '允许绕行或就近落站', '放宽了间距限制', '进一步放宽了间距限制', '允许移动新站'][level]}。`,
    draw: '按顺序点车站或空白处。', code: '源代码', data: '示例城市数据', stops: (n: number) => n + ' 站',
    newLine: (n: number) => 'N' + n + ' 线', newStop: (n: number) => '新站 ' + n,
    title: '地铁线路图', city: '城市', open: '打开 JSON', drop: '请把线网 JSON 文件拖到这里。',
    options: '地图设置', names: '站名语言', original: '原始站名',
    paper: '纸张', paperSizes: { city: '跟着城市走', poster: '竖版海报', phone: '手机', square: '正方形', landscape: '横版' },
    paperFit: (target: number, actual: number) => `目标 ${target.toFixed(2)}∶1，实际 ${actual.toFixed(2)}∶1。`,
    style: '画法', transit: '线网图', classic: '经典', bilingual: '中文 + English',
    size: '基准字号', spread: '中心放大程度', light: '浅色', dark: '深色', theme: '外观',
    save: '导出', scale: 'PNG 倍率', fitPng: '缩到允许的尺寸', sizeLimit: '此倍率超过 PNG 尺寸上限。', language: '界面语言', close: '关闭',
    loading: '正在绘制线路图…', map: '地铁线路图', fit: '显示全图', plus: '放大', minus: '缩小',
    hint: '拖动或使用方向键平移，双指、滚轮或加减键缩放，双击或按 0 复位。',
    counts: (lines: number, stations: number) => `${lines} 条线路 · ${stations} 座车站`,
  },
}

export function explain({ code, field }: Problem, locale: Locale) {
  const [line, column] = field.split(':')
  const messages: Record<Problem['code'], [string, string]> = {
    json: field
      ? [`Check the JSON syntax at line ${line}, column ${column}.`,
        `请检查 JSON 第 ${line} 行第 ${column} 列附近的格式。`]
      : ['The file contains invalid JSON, so check the brackets, quotes and commas.', 'JSON 格式有误，请检查括号、引号和逗号。'],
    object: [`${field} must be an object.`, `${field} 应该是一个对象。`],
    list: [`${field} must be an array.`, `${field} 应该是一个数组。`],
    string: [`${field} must contain valid text.`, `${field} 应该是有效的文本。`],
    duplicate: [`${field} repeats an earlier ID.`, `${field} 的编号与前面的编号重复了。`],
    coordinate: [`${field} is not a valid coordinate.`, `${field} 的坐标无效，请检查数值和范围。`],
    color: [`${field} needs a six-digit colour such as #0077AA.`, `${field} 应该是 #0077AA 这样的六位颜色值。`],
    mode: [`${field} must be metro, rail, tram or monorail.`, `${field} 只能是 metro、rail、tram 或 monorail。`],
    water: [`${field} is not valid river or water-area data.`, `${field} 的河流或水域数据无效。`],
    unknown: [`${field} refers to a station missing from stations.`, `${field} 引用的车站不在 stations 中。`],
    pair: [`${field} must contain two station IDs.`, `${field} 需要包含两个车站编号。`],
    empty: ['At least one route must connect two different stations.', '至少要有一条线路连接两个不同的车站。'],
    read: ['The network could not be read as UTF-8 text.', '无法将线网文件读取为 UTF-8 文本。'],
    engine: ['Reload the page to restart the map engine.', '绘图程序无法运行，请刷新页面重试。'],
    route: field
      ? [`No visible track fits between stops ${line} and ${column}. Try moving a stop.`,
        `第 ${line} 站到第 ${column} 站之间画不出可见的轨道，请换个落站位置。`]
      : ['No route here. Undo the last stop and try another point.', '这里无法布线。请撤销上一个站，换个位置。'],
    replay: [`The previous map is still open. Undo ${field} and place its stops again before changing the layout.`,
      `已保留原图。请先撤销 ${field} 并重新落点，再更换版式。`],
    layout: ['The map engine could not place these stations.', '绘图程序无法为这些车站排出线路图。'],
    export: ['The image could not be exported at this size.', '当前尺寸的图片无法导出，请尝试更小的倍率。'],
    single: ['Open one network file at a time.', '请一次打开一个线网文件。'],
  }
  return messages[code][locale === 'zh' ? 1 : 0]
}
