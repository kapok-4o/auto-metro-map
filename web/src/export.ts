import { bounds } from './view.ts'

const limit = 16384
const area = 80_000_000
export type PngScale = 1 | 2 | 3 | 'fit'
export const pngScales = [1, 2, 3] as const

export function svgBlob(svg: string) {
  return new Blob([svg], { type: 'image/svg+xml;charset=utf-8' })
}

export function pngSize(sourceWidth: number, sourceHeight: number, scale: PngScale) {
  if (scale === 'fit' && [sourceWidth, sourceHeight].every(n => Number.isFinite(n) && n > 0)) {
    const factor = Math.min(1, limit / sourceWidth, limit / sourceHeight, Math.sqrt(area / sourceWidth / sourceHeight))
    const width = Math.max(1, Math.floor(sourceWidth * factor))
    const height = Math.max(1, Math.floor(sourceHeight * factor))
    if (width <= limit && height <= limit && width * height <= area) return { width, height }
  }
  const factor = typeof scale === 'number' ? scale : 0
  const width = sourceWidth * factor
  const height = sourceHeight * factor
  // Reject unusual coordinate scales before allocating the canvas.
  if (![1, 2, 3].includes(factor) || !Number.isInteger(width) || !Number.isInteger(height) ||
    width < 1 || height < 1 || width > limit || height > limit || width * height > area) {
    throw new RangeError('Unsupported PNG dimensions')
  }
  return { width, height }
}

export function pngOptions(svg: string) {
  const { width, height } = bounds(svg)
  const scales = pngScales.filter(scale => {
    try {
      pngSize(Math.ceil(width), Math.ceil(height), scale)
      return true
    } catch { return false }
  })
  return scales
}

async function rasterize(svg: Blob, scale: PngScale) {
  const url = URL.createObjectURL(svg)
  try {
    const image = new Image()
    image.src = url
    await image.decode()
    const { width, height } = pngSize(image.naturalWidth, image.naturalHeight, scale)
    const canvas = document.createElement('canvas')
    canvas.width = width
    canvas.height = height
    const context = canvas.getContext('2d')
    if (!context) throw Error()
    context.drawImage(image, 0, 0, width, height)
    return await new Promise<Blob>((resolve, reject) =>
      canvas.toBlob(blob => blob ? resolve(blob) : reject(Error()), 'image/png'))
  } finally {
    URL.revokeObjectURL(url)
  }
}

export async function download(svg: string, title: string, format: 'svg' | 'png', scale: PngScale) {
  const source = svgBlob(svg)
  const blob = format === 'svg' ? source : await rasterize(source, scale)
  const link = document.createElement('a')
  link.download = `${title.replace(/[^\p{L}\p{N}._ -]/gu, '_').slice(0, 96) || 'metro'}.${format}`
  const url = URL.createObjectURL(blob)
  link.href = url
  link.click()
  // Some browsers begin reading the URL only after this click has returned.
  window.setTimeout(() => URL.revokeObjectURL(url), 30_000)
}
