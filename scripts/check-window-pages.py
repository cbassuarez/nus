#!/usr/bin/env python3
"""Native app routing checks. Synthetic NUS input, native menu actions,
real CEF renderer and disposable profile. Pass the macOS .app as argv[1].
"""
import http.server
import threading
from pathlib import Path

exec(compile(Path(__file__).with_name('check-settings.py').read_text().split('base=run(')[0], 'check-settings.py', 'exec'))

page = b'''<!doctype html><title>Window input test</title>
<style>body{margin:0;min-height:2000px}input,button,select{position:absolute;left:20px;width:180px;height:40px}
input{top:20px}button{top:90px}select{top:160px}video{position:absolute;top:20px;left:260px;width:320px;height:180px}</style>
<input><button>Click</button><select><option>One</option><option>Two</option></select>
<video autoplay muted playsinline></video><canvas width="320" height="180" hidden></canvas>
<script>
const input=document.querySelector('input'), button=document.querySelector('button'),
  select=document.querySelector('select'),c=document.querySelector('canvas'),
  v=document.querySelector('video'),ctx=c.getContext('2d');
let clicks=0, drag=false, releases=0;
button.onclick=()=>{clicks++;if(location.pathname==='/dialog') alert('Page dialog')};
document.onmouseup=()=>releases++;
document.onmousemove=e=>{if(e.buttons===1)drag=true};
v.srcObject=c.captureStream(12);ctx.fillStyle='#5378b2';
setInterval(()=>ctx.fillRect(0,0,320,180),80);v.play();
</script>'''

class Fixture(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_): pass

    def do_GET(self):
        self.send_response(200)
        self.send_header('Content-type','text/html')
        self.send_header('Content-length', str(len(page)))
        self.send_header('Cache-Control','no-store')
        self.end_headers()
        self.wfile.write(page)

server = http.server.ThreadingHTTPServer(('127.0.0.1',0),Fixture)
threading.Thread(target=server.serve_forever,daemon=True).start()
url = f'http://127.0.0.1:{server.server_port}'
prefs = {'behavior':{'hatch_background':False,'hatch_status':False,'splash':'None'},'motion':{'register':0.5,'reduce':True}}
os.environ['NUS_SHOT_SIZE']='1200x850'
# A reload destroys the sentinel. A new tab or navigation during Keep
# loses the edited input and all the event counters.
try:
    run('pip-and-settings',f'''foreground
tab {url}/main
wait 2000
eval window.sentinel='preserved'
awaitreply preserved
headerclick settings
wait 300
assertpane settings
shot over-page
key cmd+r
key cmd+shift+r
wait 400
key esc
wait 400
assertpane web
eval window.sentinel || 'reloaded'
awaitreply preserved
pip
wait 600
pipassert open
shot embedded-player
pipforeground
wait 450
assertkeywindow pip
nativewindow key r cmd
wait 300
nativewindow key r cmdshift
wait 350
appmenu Reload
wait 350
appmenu HardReload
wait 700
pipassert open
eval window.sentinel || 'reloaded'
awaitreply preserved
foreground
wait 350
assertkeywindow main
pagepoint 60 110
wait 250
pipassert open
eval clicks
awaitreply 1
pagepoint 420 110
wait 450
pipassert closed
eval releases
awaitreply 1
nativewindow key r cmd
wait 1000
eval window.sentinel || 'reloaded'
awaitreply reloaded''',prefs)
    run('cold-little',f'''foreground
little {url}/first
wait 2300
assertkeywindow little
assertlittle page
nativewindow click 0.12 0.11
wait 200
nativewindow key a
wait 300
littlekeep
wait 550
eval input.value
awaitreply a''',prefs)
    run('little',f'''foreground
tab {url}/main
wait 1400
eval window.sentinel='main'
awaitreply main
little {url}/little
wait 1900
assertkeywindow little
assertlittle page
appmenu Reload
wait 1000
eval window.sentinel || 'reloaded'
awaitreply main
nativewindow click 0.12 0.11
wait 250
nativewindow key a
wait 250
littlekey b
wait 150
appmenu SelectAll
wait 200
littlekey z
littleime é
wait 300
nativewindow click 0.12 0.205
wait 200
littledrag 30 265 200 280
wait 250
littleright 100 310
wait 350
assertlittle menu
littlekey esc
wait 250
assertlittle page
littleclick 70 180
wait 350
assertlittle select
littlekey down
littlekey enter
wait 300
littlewheel 70 310 -3
wait 500
littlekeep
wait 650
assertlittle closed
assertkeywindow main
eval [input.value, clicks, drag, select.value, scrollY>0].join('|')
awaitreply zé|1|true|Two|true''',prefs)
    run('little-dialog',f'''foreground
little {url}/dialog
wait 1900
assertkeywindow little
littleclick 60 110
wait 350
assertlittle dialog
littlekey cmd+r
appmenu Reload
wait 600
assertlittle dialog
littlekey esc
wait 350
assertlittle page
littlekeep
wait 500
eval clicks
awaitreply 1''',prefs)
    # Both panes have a video. Returning must find the player that was
    # focused when PiP opened, even after focus moves to the other pane.
    run('split-player',f'''foreground
tab {url}/left
wait 1300
tab {url}/right
wait 1800
pane join 1
wait 550
assertlayout split=yes left=web right=web focus=right
pip
wait 600
pipassert open
focus left
piptransportcheck
pipclick return
wait 350
pipassert closed
assertlayout focus=right
eval location.pathname
awaitreply /right''',prefs)
    clickprefs = copy.deepcopy(prefs)
    clickprefs['behavior']['pip_policy'] = {'click_app': True}
    run('click-to-close',f'''foreground
tab {url}/click
wait 2000
pip
wait 650
pipassert open
pagepoint 420 110
wait 350
pipassert closed
eval releases
awaitreply 0''',clickprefs)
finally:
    server.shutdown()
    server.server_close()
