export function svgBlob(svg: string) {
  return new Blob([svg], { type: 'image/svg+xml;charset=utf-8' })
}

export function pngSize(sourceWidth: number, sourceHeight: number, scale: number) {
  const width = sourceWidth * scale
  const height = sourceHeight * scale
  // Reject unusual coordinate scales before allocating the canvas.
  if (![1, 2, 3].includes(scale) || !Number.isInteger(width) || !Number.isInteger(height) ||
    width < 1 || height < 1 || width > 16384 || height > 16384 || width * height > 80_000_000) {
    throw new RangeError('Unsupported PNG dimensions')
  }
  return { width, height }
}

async function rasterize(svg: Blob, scale: number) {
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

export async function download(svg: string, title: string, format: 'svg' | 'png', scale: number) {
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
