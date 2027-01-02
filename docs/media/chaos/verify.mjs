import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'

// Recompute the lengths without the image renderer or the histogram code.
const rows = readFileSync('steps.csv', 'utf8').trim().split('\n').slice(1)
const counts = rows.map(line => line.split(',').map(Number))
assert.equal(counts.length, 16)
const bins = Array(32).fill(0)
let x = 0, y = 0

function advance() {
  const u = Math.sin(-1.4 * y) + Math.cos(-1.4 * x)
  const v = Math.sin(1.6 * x) + 0.7 * Math.cos(1.6 * y)
  const step = Math.hypot(u - x, v - y)
  x = u
  y = v
  return step
}

for (let t = 0; t < 1024; t++) advance()

// Show each interval by its lower bound. Ties go to the shorter step.
function leaders(sample) {
  const fine = [...sample.keys()].sort((a, b) => sample[b] - sample[a])
  const pairs = sample.filter((_, i) => i % 2 === 0)
    .map((value, i) => value + sample[2*i + 1])
  const coarse = 2 * pairs.indexOf(Math.max(...pairs))
  return [fine[0], fine[1], coarse].map(i => (i / 10).toFixed(1))
}

console.log('\n  Step lengths   /   1M steps per block\n')
console.log('  Bin width       0.1             0.2')
console.log('  Block        First   Second    First\n')
for (let n = 1; n <= 8; n++) {
  const sample = Array(32).fill(0)
  for (let t = 0; t < 1_000_000; t++) {
    const index = Math.floor(10 * advance())
    assert(index < bins.length)
    bins[index]++
    sample[index]++
  }
  const [first, second, pair] = leaders(sample)
  console.log('    0' + n + '          ' + first + '     ' + second + '       ' + pair)
}

const [first, second, pair] = leaders(bins)
console.log('\n  All 8M        ' + first + '     ' + second + '       ' + pair)
console.log('\n  Each column shows the lower edge.')

counts.forEach((row, i) => {
  const low = bins[i * 2], high = bins[i * 2 + 1]
  const sum = low + high
  assert.deepEqual(row, [2*i/10, (2*i+1)/10, (2*i+2)/10, low, high, sum, +(sum/80000).toFixed(4)])
})
console.log('\n  All 32 counts match steps.csv.\n')
