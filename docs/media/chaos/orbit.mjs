// The shell and the canvas step through the same orbit, in the same order.
export const steps = 8_000_000
export const duration = 6000

export function orbit(visit) {
  const { sin, cos, sqrt } = Math
  const [a, b, c, d] = [-1.4, 1.6, 1, 0.7]
  let x = 0, y = 0, i = -1024

  return function advance(end) {
    for (; i < end; i++) {
      const X = sin(a * y) + c * cos(a * x)
      const Y = sin(b * x) + d * cos(b * y)
      const dx = X - x, dy = Y - y
      x = X
      y = Y
      if (i >= 0) visit(x, y, sqrt(dx * dx + dy * dy))
    }
  }
}

const stops = [[80,255,255],[65,174,255],[101,124,255],[174,112,255],
               [248,102,249],[255,67,118],[255,137,49],[255,244,117]]
export function color(step, rgb = []) {
  const t = Math.min(6.9999, step * 7 / 3.2)
  const j = Math.floor(t), f = t - j
  for (let i = 0; i < 3; i++) {
    rgb[i] = Math.round(stops[j][i] * (1-f) + stops[j+1][i] * f)
  }
  return rgb
}

export function draw(canvas) {
  const { width: w, height: h } = canvas
  const ctx = canvas.getContext('2d', { alpha: false })
  const image = ctx.createImageData(w, h)
  const pixels = image.data
  const density = new Float32Array(w * h)
  const travel = new Float32Array(w * h)
  const bg = [7, 5, 22], rgb = [0, 0, 0]
  const marked = new Uint8Array(w * h)
  const changed = new Uint32Array(w * h)
  let size = 0
  for (let k = 0; k < density.length; k++) {
    pixels.set([7, 5, 22, 255], 4 * k)
  }

  // Make the first arrivals legible even on a small screen. This layer
  // only displays samples from the orbit. It never feeds the density grid.
  const points = new OffscreenCanvas(w, h)
  const dots = points.getContext('2d')
  let seen = 0

  function deposit(k, weight, distance) {
    density[k] += weight
    travel[k] += weight * distance
    if (weight && !marked[k]) {
      marked[k] = 1
      changed[size++] = k
    }
  }

  function paint(k) {
    const mass = density[k]
    color(travel[k] / mass, rgb)
    const value = 0.25 * Math.log1p(mass)
    const highlight = Math.max(0, value - 0.83) * 130
    for (let c = 0; c < 3; c++) {
      pixels[4*k+c] = bg[c] + rgb[c] * value + highlight
    }
  }

  const advance = orbit((x, y, length) => {
    const u = w / 2 + 435 * (x - 0.28)
    const v = h / 2 - 435 * (y - 0.115)
    if (seen++ < 20_000) {
      dots.fillStyle = 'rgb(' + color(length).join(',') + ')'
      dots.fillRect(u - 2, v - 2, 4, 4)
    }
    const i = Math.floor(u), j = Math.floor(v)
    if (i < 0 || i + 1 >= w || j < 0 || j + 1 >= h) throw Error('Expand plot')
    const f = u - i, g = v - j, k = j * w + i
    deposit(k,         (1 - f) * (1 - g), length)
    deposit(k + 1,     f * (1 - g),       length)
    deposit(k + w,     (1 - f) * g,       length)
    deposit(k + w + 1, f * g,             length)
  })

  return function drawThrough(elapsed) {
    // Take smaller batches at first so the individual points are visible.
    const t = Math.min(1, elapsed / duration)
    const end = Math.round(steps * t ** 5 * (6 - 5 * t))
    advance(end)
    // A dense pixel may have received thousands of points in this frame.
    while (size) {
      const k = changed[--size]
      paint(k)
      marked[k] = 0
    }
    ctx.putImageData(image, 0, 0)
    if (end < 800_000) {
      ctx.globalAlpha = 0.86 * (1 - Math.sqrt(end / 800_000))
      ctx.drawImage(points, 0, 0)
      ctx.globalAlpha = 1
    }
    return end
  }
}
