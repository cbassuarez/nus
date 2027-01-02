import { createServer } from 'node:http'
import { readFileSync } from 'node:fs'
import { color } from './orbit.mjs'

export function table(bins) {
  const rows = ['From,Split,To,Lower,Upper,Total,Share (%)']
  const total = bins.reduce((a,b) => a+b)
  for (let i = 0; i < bins.length; i += 2) {
    const edges = [i, i+1, i+2].map(k => (k/10).toFixed(1))
    const n = bins[i]+bins[i+1]
    rows.push([...edges,bins[i],bins[i+1],n,(100*n/total).toFixed(4)].join(','))
  }
  return rows.join('\n') + '\n'
}

export function report(bins) {
  const total = bins.reduce((a,b) => a+b)
  const pct = n => (100*n/total).toFixed(2) + '%'
  const shade = (s,rgb) => '\x1b[38;2;' + rgb.join(';') + 'm' + s + '\x1b[0m'
  const bar = (s,i) => shade(s, color((i+.5)/10))
  const say = console.log
  say('\n  Clifford map      ' + total.toLocaleString('en-US') + ' steps\n')
  say('  Share of steps by length\n')
  for (let y = 15; y >= 0; y--) {
    const tick = y % 4 === 3
    let line = tick ? (3*(y+1)/4+'% ').padStart(6) : '      '
    for (let i = 0; i < bins.length; i++) {
      const height = Math.round((100 * bins[i]/total * 4/3 - y) * 8)
      line += height > 0 ? bar(' ▁▂▃▄▅▆▇█'[Math.min(8,height)], i)
                         : tick ? shade('─',[74,80,123]) : ' '
    }
    say(line)
  }
  say('      0   0.4 0.8 1.2 1.6 2.0 2.4 2.8 3.2\n')
  say('  Peak bins           Steps      Share')
  const peaks = [...bins.keys()].sort((a,b) => bins[b] - bins[a])
  for (const i of peaks.slice(0,2)) {
    const count = bins[i].toLocaleString('en-US').padStart(9)
    say('  ' + bar('■ ',i) + (i/10).toFixed(1) + '–' + ((i+1)/10).toFixed(1) +
        '      ' + count + '     ' + pct(bins[i]))
  }
  say()
}

export function serve() {
  const script = readFileSync(new URL('./orbit.mjs', import.meta.url))
  const html = `<!doctype html><meta charset=utf-8><title>Clifford attractor</title>
    <style>body{margin:0;background:#070516;display:grid;place-items:center;height:100vh}
    canvas{display:block;width:min(100vw,100vh * 1600/1400)}</style>
    <canvas width="1600" height="1400" aria-label="Clifford attractor colored by step length"></canvas>
    <script type=module>
    import { draw, duration } from './orbit.mjs'
    const plot = draw(document.querySelector('canvas'))
    const reduced = matchMedia('(prefers-reduced-motion: reduce)')
    let start
    function frame(now) {
      start ??= now
      const elapsed = reduced.matches ? duration : now - start
      plot(elapsed)
      if (elapsed < duration) requestAnimationFrame(frame)
      else document.title = 'Clifford map'
    }
    requestAnimationFrame(frame)
    </script>`
  const server = createServer((req,res) => {
    if (req.url === '/orbit.mjs') {
      res.setHeader('Content-Type','text/javascript; charset=utf-8')
      res.end(script)
    } else if (req.url === '/') {
      res.setHeader('Content-Type','text/html; charset=utf-8')
      res.end(html)
    } else {
      res.writeHead(404).end()
    }
  })
  server.listen(Number(process.env.PORT || 6175),'127.0.0.1',() => {
    console.log('  http://127.0.0.1:' + server.address().port + '/')
  })
}
