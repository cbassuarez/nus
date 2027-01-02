// Read five projected Moon positions from shadow. Draw the silhouettes with
// the Kitty graphics protocol. Their radii and offsets are in solar radii.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'

const samples = readFileSync(0, 'utf8').trim().split('\n').map(line => {
  const [utc, x, y, r, coverage] = line.split(',')
  return { time: utc.slice(0, 5), x: +x, y: +y, r: +r, coverage: +coverage }
})
assert.equal(samples.length, 5)
const side = 192, width = samples.length * side
const image = Buffer.alloc(width * side * 4)

for (const [i, moon] of samples.entries()) {
  let disc = 0, shaded = 0
  for (let row = 0; row < side; row++) {
    for (let col = 0; col < side; col++) {
      const x = (col + 0.5 - side/2) / 78
      const y = (side/2 - row - 0.5) / 78
      const radius = Math.hypot(x, y)
      const hidden = Math.hypot(x - moon.x, y - moon.y) < moon.r
      const offset = (row * width + i * side + col) * 4
      if (radius <= 1) {
        disc++
        if (hidden) shaded++
        const rgb = hidden ? [13, 11, 30] : [255, 225 - 60*radius, 109 - 70*radius]
        image.set([...rgb, 255], offset)
      } else if (radius < 1.026) {
        image.set([255, 221, 147, 168], offset)
      }
    }
  }
  // Check the raster against the model's analytic disc overlap.
  assert(Math.abs(shaded / disc - moon.coverage) < 0.002)
}

const labels = fn => '  ' + samples.map(p => fn(p).padStart(7).padEnd(10)).join('').trimEnd()
console.log(labels(p => p.time))
const data = image.toString('base64')
let params = 'a=T,f=32,q=2,s=' + width + ',v=' + side + ',c=50,r=6,'
process.stdout.write('  ')
for (let i = 0; i < data.length; i += 4096) {
  const more = i + 4096 < data.length ? 1 : 0
  process.stdout.write('\x1b_G' + params + 'm=' + more + ';' + data.slice(i, i+4096) + '\x1b\\')
  params = ''
}
console.log('\n' + labels(p => (p.coverage*100).toFixed(1) + '%') + '\n')
