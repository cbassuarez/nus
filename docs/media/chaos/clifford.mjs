import { writeFileSync } from 'node:fs'
import { orbit, steps } from './orbit.mjs'
import * as plot from './plot.mjs'

const bins = new Uint32Array(32)
const advance = orbit((x, y, length) => {
  const k = Math.floor(10 * length)
  if (k >= bins.length) throw Error('Extend the bins')
  bins[k]++
})
advance(steps)

if (process.argv.includes('--csv')) {
  const csv = plot.table(bins)
  writeFileSync('steps.csv', csv, {
    flag: 'wx'
  })
}
plot.report(bins)
plot.serve()
