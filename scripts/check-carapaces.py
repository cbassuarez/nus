#!/usr/bin/env python3
"""Native material settings, transparency, activity and relaunch checks.

Run with the bundled Python (Pillow) and a freshly built .app. The background
runner prepares a hidden copy. Only settings.json crosses a relaunch.
Settings use the app's real hit targets and click handlers. Screenshots are
GPU readbacks; deterministic source fixtures supplement a real shell job.
"""
import copy
import importlib.util
import json
import os
import re
from pathlib import Path
import signal
import subprocess
import sys
import tempfile

from PIL import Image, ImageChops, ImageStat


spec = importlib.util.spec_from_file_location('runner', Path(__file__).with_name('run-background.py'))
runner = importlib.util.module_from_spec(spec)
spec.loader.exec_module(runner)
bundle = Path(sys.argv[1] if len(sys.argv) > 1 else '/tmp/nus-carapace-review.app').resolve()
root = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else Path(tempfile.mkdtemp(prefix='nus-carapaces-'))
if root == bundle or bundle in root.parents:
    sys.exit('Choose an evidence directory outside the input bundle')
root.mkdir(parents=True, exist_ok=True)
print(f'Evidence: {root}', flush=True)
materials = ['Plain', 'OpenCorners', 'Enamel', 'Mercury', 'Clasp', 'Dither', 'Glass']
sources = ['Work', 'Loading', 'Completion', 'Attention', 'Typing', 'Media']
runs = {}


def run(name, steps, prefs=None, *, face='paper', width=1200, height=900, reuse=False):
    directory = root / name
    directory.mkdir(exist_ok=reuse)
    case = Path(tempfile.mkdtemp(prefix='case-', dir=workspace))
    profile = case / 'profile'
    profile.mkdir()
    (profile / 'onboarded').write_text('skip')
    count = runs.get(name, 0) + 1
    runs[name] = count
    if reuse:
        settings = (directory / f'settings-{count-1}.json').read_bytes()
    else:
        settings = json.dumps(prefs or {
            'window_rect': [70, 70, width, height],
            'motion': {'register': 0.5, 'reduce': False},
            'behavior': {'splash': 'None', 'update_checks': False, 'then': 'Prompt',
                         'hatch_status': False, 'hatch_background': False, 'keep_alive': 'Off'},
        }).encode()
    (profile / 'settings.json').write_bytes(settings)
    script = case / 'check.shot'
    script.write_text('wait 500\n' + steps + '\n')
    (directory / f'check-{count}.shot').write_bytes(script.read_bytes())
    # The real-shell activity case runs only sleep in the disposable home.
    env = {k: v for k, v in environment.items()
           if k in ('LANG', 'USER', 'TMPDIR', '__CF_USER_TEXT_ENCODING', 'LC_ALL', 'CI')}
    env.update(PATH='/usr/bin:/bin:/usr/sbin:/sbin', SHELL='/bin/zsh', HOME=str(case), ZDOTDIR=str(case),
               XDG_CONFIG_HOME=str(case), NUS_PORTS_FIXTURE='1', NUS_SHOT_BACKGROUND='1',
               NUS_SHOT_DIR=str(case), NUS_SHOT=str(script), NUS_SHOT_OUT=str(directory / 'screens'),
               NUS_MODE=face, NUS_SHOT_SIZE=f'{width}x{height}')
    log_path = directory / f'run-{count}.log'
    with log_path.open('w') as output, subprocess.Popen([exe], cwd=case, env=env, start_new_session=True,
            stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT) as proc:
        try:
            proc.wait(timeout=150)
        finally:
            if proc.poll() is None:
                runner.signal_group(proc.pid, signal.SIGKILL)
                proc.wait()
            drained = runner.drain_group(proc.pid)
    assert drained, f'{name}: background helper failed to exit'
    assert not any(os.path.lexists(profile / key) for key in ('.vault-lock', '.vault-id')), 'Expected disposable vault'
    log = log_path.read_text()
    assert proc.returncode == 0 and runner.MARKER.decode() + ' passed' in log and not any(
        error in log for error in ('panicked', 'shot: unknown step', 'tried to run event handler, but no handler was set')
    ), f'{name}: {log_path}\n{log[-6000:]}'
    medians = []
    for line in steps.splitlines():
        if line.startswith('shot '):
            path = directory / 'screens' / f'{line.split()[1]}-{face}.png'
            with Image.open(path) as image:
                assert image.width > 100 and image.height > 100, f'Empty screenshot: {path}'
                size = re.search(re.escape(str(path)) + r' \((\d+)×(\d+) px at ([\d.]+)×\)', log)
                assert size and image.width == round(width * float(size[3])), f'Wrong logical capture width: {path}'
                if name.startswith('visual-'):
                    luma = ImageStat.Stat(image.convert('L')).median[0]
                    assert (luma < 64 if face == 'ink' else luma > 192), f'Wrong {face} background in {path}: {luma}'
                    medians.append(luma)
    if medians:
        print(name, 'median luma range', min(medians), max(medians), flush=True)
    print('PASS', name, 'relaunch' if reuse else '', flush=True)
    saved = (profile / 'settings.json').read_bytes()
    (directory / f'settings-{count}.json').write_bytes(saved)
    return json.loads(saved)


def click(hit, *, selected=True):
    # Opening the tab resets its scroll before seeking downward. Every
    # selection is routed through the same mouse handler as a user click.
    steps = ['looktab 1', 'wait 150', f'settingseek {hit}', f'settingclick {hit}', 'wait 150']
    if selected:
        steps.append(f'assertchoice {hit}')
    return '\n'.join(steps) + '\n'


def source_click(source, enabled):
    # A source chip's hit is its NEXT value, so its selected state has the
    # opposite bool after enabling it. Disabled values are checked in saved
    # preferences and by the quiet-source run below.
    steps = click(f'ReactTo({source}, {str(enabled).lower()})', selected=False)
    if enabled:
        steps += f'assertchoice ReactTo({source}, false)\n'
    return steps


def drag(slider, value):
    return f'looktab 1\nwait 150\nsettingseek Slider({slider},\nsliderdrag {slider} {value}\nwait 200\n'


def same_edge(name, a, b, face='paper', depth=12):
    directory = root / name / 'screens'
    with Image.open(directory / f'{a}-{face}.png') as first, Image.open(directory / f'{b}-{face}.png') as second:
        assert first.size == second.size
        w, h = first.size
        # Ignore pane content/caret clocks; inspect only the outer material.
        n = round(w / 1200 * depth)
        strips = [(0, 0, w, n), (0, h - n, w, h), (0, 0, n, h), (w - n, 0, w, h)]
        return all(ImageChops.difference(first.crop(r), second.crop(r)).getbbox(alpha_only=False) is None for r in strips)


def edge_histograms(alpha, start, end):
    # Logical pixel distances from the nearest outer edge. Exclude corners.
    w, h = alpha.size
    a, b = (round(w / 1200 * depth) for depth in (start, end))
    strips = [(w // 8, a, 7 * w // 8, b), (w // 8, h - b, 7 * w // 8, h - a),
              (a, h // 8, b, 7 * h // 8), (w - b, h // 8, w - a, 7 * h // 8)]
    return [alpha.crop(rect).histogram() for rect in strips]


def dither_coverage(alpha, name, start, end):
    coverage = []
    for hist in edge_histograms(alpha, start, end):
        solid = sum(hist[240:])
        assert hist[0] and solid, f'{name}: missing clear gaps or solid dots at {start}–{end} px'
        assert hist[0] + solid > 0.99 * sum(hist), f'{name}: individual dots became translucent'
        coverage.append(solid / sum(hist))
    print(name, f'{start}–{end} px coverage by edge', [round(v, 3) for v in coverage], flush=True)
    return coverage


def check_transparency():
    directory = root / 'native-clicks'
    log = (directory / 'run-1.log').read_text()
    mode = re.search(r'surface alpha modes .* → (\w+)', log)
    assert mode, 'Missing surface alpha mode'
    if mode[1] in ('Auto', 'Opaque'):
        print('SKIP alpha readback on opaque target', flush=True)
        return
    for name in ('sparse', 'dense', 'thin', 'smooth', 'fluted', 'no-fade', 'fade', 'fade-home'):
        with Image.open(directory / 'screens' / f'{name}-paper.png') as image:
            alpha = image.getchannel('A')
            w, h = alpha.size
            assert alpha.getpixel((w // 2, h // 2)) == 255, f'{name}: transparency leaked into the content'
            if name in ('smooth', 'fluted'):
                assert all(sum(hist[1:255]) for hist in edge_histograms(alpha, 2, 10)), f'{name}: no translucent glass'
                continue
            # Depth is measured from the desktop. The core starts after
            # the fade and ends where the opaque content begins.
            spread = 0 if name == 'no-fade' else 6 if name in ('sparse', 'dense') else 18
            start, end = (0, 2) if name == 'thin' else (2, 10)
            core = dither_coverage(alpha, name, spread + start, spread + end)
            target = 0.2 if name == 'sparse' else 0.8
            assert all(abs(v - target) < 0.12 for v in core), f'{name}: wrong core coverage'
            if name in ('fade', 'fade-home'):
                # A 12 px core and 18 px fade. Check all four edges, both on
                # the settings page and around the applied workspace.
                inner = dither_coverage(alpha, name, 13, 17)
                middle = dither_coverage(alpha, name, 7, 11)
                outer = dither_coverage(alpha, name, 1, 5)
                assert all(c > i > m > o and o < 0.30 for c, i, m, o in zip(core, inner, middle, outer)), \
                    f'{name}: expected decreasing density toward the desktop'
            if name in ('no-fade', 'fade', 'fade-home'):
                limit = spread + 12
                assert all(hist[255] == sum(hist) for hist in edge_histograms(alpha, limit + 1, limit + 4)), \
                    f'{name}: transparent pixels beyond {limit} px'


with tempfile.TemporaryDirectory(prefix='nus-background-') as tmp:
    workspace = Path(tmp).resolve()
    environment = {k: v for k, v in os.environ.items() if not k.startswith('NUS_')}
    environment['CI'] = '1'
    exe = runner.prepare(bundle, workspace, environment)
    base = run('bootstrap', click('Material(Dither)') + click('Reaction(Expressive)')
               + 'home\ncarapacefixture idle\nwait 100\ncarapacefixture typing\nwait 100\ncarapacestate quiet\n'
                 'carapacefixture media\nwait 100\ncarapacestate quiet\nshot defaults')
    assert base['surface']['react_to'] == {
        'work': True, 'loading': True, 'completion': True, 'attention': True, 'typing': False, 'media': False,
    }, 'Typing and media must remain opt-in on a new profile'
    assert base['surface']['dither_spread'] == 14.0 and base['surface']['dither_fade'] == 'Both'
    base['surface'].update(shell='Stroke', shell_width=12.0, shell_radius=14.0)
    base['motion']['reduce'] = False
    base['behavior'].update(splash='None', update_checks=False, then='Prompt')

    steps = click('Shell(Band)') + 'shot band\n' + click('Shell(Stroke)')
    steps += ''.join(click(f'Material({material})') for material in materials)
    steps += click('GlassFinish(Frosted)') + click('GlassCut(Channel)') + drag('GlassGrooves', 0.75)
    steps += click('GlassFace(Reverse)') + click('GlassCut(Twist)') + drag('GlassSpacing', 0.5)
    steps += click('GlassFinish(Prismatic)') + drag('FrameLight', 0.75)
    steps += drag('GlassFluting', 0) + 'shot smooth\n' + drag('GlassFluting', 1) + 'shot fluted\n'
    steps += click('FramePixels(true)') + 'shot pixels\n' + click('FramePixels(false)') + 'shot surface\n'
    steps += ''.join(click(f'Reaction({reaction})') for reaction in ['Still', 'Subtle', 'Expressive'])
    for source in sources:
        if source not in ['Typing', 'Media']:
            steps += source_click(source, False)
        steps += source_click(source, True)
        if source in ['Typing', 'Media']:
            steps += source_click(source, False) + source_click(source, True)
    steps += click('Material(Enamel)') + drag('GoldTrim', 0.5)
    steps += click('Material(Clasp)') + drag('ClaspLength', 0.5)
    steps += click('Material(Mercury)') + click('MercuryFlow(Reverse)') + drag('MercurySpeed', 0.6)
    steps += drag('MercuryRipple', 0.7) + 'shot moving-a\nwait 700\nshot moving-b\n'
    steps += click('MercuryFlow(Paused)') + 'shot paused-a\nwait 500\nshot paused-b\n'
    steps += click('Material(Dither)') + click('DitherFade(Inside)') + click('DitherFade(Even)')
    steps += click('DitherFade(Desktop)') + drag('DitherSpread', 0.25)
    for pattern in ['Ordered', 'Dots', 'Scatter']:
        steps += click(f'DitherPattern({pattern})') + f'settingsbounds\nshot {pattern.lower()}\n'
    steps += drag('DitherDensity', 15 / 95) + 'shot sparse\n' + drag('DitherDensity', 75 / 95) + 'shot dense\n'
    steps += drag('DitherSpread', 0) + 'shot no-fade\n'
    steps += drag('DitherSpread', 0.75) + 'shot fade\nhome\nwait 250\nshot fade-home\n'
    steps += drag('DitherSize', 6 / 11)
    steps += drag('ShellWidth', 1 / 11) + 'shot thin\n' + drag('ShellWidth', 1)
    steps += 'looktab 1\nwait 150\nshot selected'
    saved = run('native-clicks', steps, base)
    assert not same_edge('native-clicks', 'moving-a', 'moving-b'), 'Mercury did not move'
    assert same_edge('native-clicks', 'paused-a', 'paused-b'), 'Pausing Mercury did not freeze the rim'
    for key, expected in dict(mercury_flow='Paused', glass_cut='Twist', glass_finish='Prismatic',
                              glass_face='Reverse', glass_grooves=4, glass_spacing=10,
                              gold_trim=0.5, clasp_length=30, dither_fade='Desktop').items():
        assert saved['surface'][key] == expected, (key, saved['surface'][key])
    assert saved['surface']['material'] == 'Dither'
    assert saved['surface']['dither_pattern'] == 'Scatter'
    assert saved['surface']['glass_fluting'] > 0.99 and saved['surface']['dither_size'] == 3.5
    assert abs(saved['surface']['dither_density'] - 0.80) < 0.01
    assert saved['surface']['dither_spread'] == 18.0
    assert not any(k.startswith('texture') for k in saved['surface'])
    assert not same_edge('native-clicks', 'smooth', 'fluted'), 'Fluting did not change the glass'
    for a, b in [('ordered', 'dots'), ('ordered', 'scatter'), ('dots', 'scatter')]:
        assert not same_edge('native-clicks', a, b), f'Dither patterns {a} and {b} gave the same edge'
    check_transparency()
    assert saved['surface']['reaction'] == 'Expressive'
    assert all(saved['surface']['react_to'][source.lower()] for source in sources)
    checks = ['looktab 1', 'wait 200', 'assertchoice Material(Dither)', 'assertchoice DitherPattern(Scatter)', 'assertchoice Reaction(Expressive)']
    checks += [f'assertchoice ReactTo({source}, false)' for source in sources]
    checks += ['shot persisted', 'home', 'carapacefixture idle', 'wait 100', 'carapacestate quiet']
    relaunched = run('native-clicks', '\n'.join(checks), reuse=True)
    for field in ['material', 'dither_pattern', 'dither_size', 'dither_density', 'dither_spread', 'glass_fluting',
                  'dither_fade', 'glass_cut', 'glass_face', 'glass_finish', 'glass_spacing', 'glass_grooves',
                  'mercury_speed', 'mercury_ripple', 'mercury_flow', 'gold_trim', 'clasp_length', 'frame_light',
                  'reaction', 'react_to']:
        assert relaunched['surface'][field] == saved['surface'][field], f'Relaunch lost {field}'

    enabled = copy.deepcopy(saved)
    steps = 'home\ncarapacefixture idle\nwait 100\ncarapacestate quiet\n'
    for source in ['work', 'output', 'typing', 'completion', 'loading', 'media']:
        steps += f'carapacefixture {source}\nwait 180\ncarapacestate active\n'
        if source == 'loading':
            steps += 'carapacestate progress:0.42\n'
        steps += f'shot {source}\ncarapacefixture idle\nwait 4500\ncarapacestate quiet\n'
    steps += ('carapacefixture work\nwait 700\nshot active-a\nwait 500\nshot active-b\n'
              'carapacefixture idle\nwait 4000\ncarapacefixture attention\nwait 1800\n'
              'carapacestate held\nshot held-a\nwait 500\nshot held-b\n')
    run('sources-enabled', steps, enabled)
    extent = saved['surface']['shell_width'] + saved['surface']['dither_spread']
    assert not same_edge('sources-enabled', 'active-a', 'active-b', depth=extent), 'Active dither did not visibly move'
    assert same_edge('sources-enabled', 'held-a', 'held-b', depth=extent), 'Held attention kept moving after settling'

    disabled = copy.deepcopy(enabled)
    disabled['surface']['react_to'] = {source.lower(): False for source in sources}
    steps = 'home\ncarapacefixture idle\nwait 100\n'
    for source in ['work', 'output', 'typing', 'completion', 'attention', 'loading', 'media']:
        steps += f'carapacefixture {source}\nwait 180\ncarapacestate quiet\n'
    run('sources-disabled', steps + 'shot quiet', disabled)

    still = copy.deepcopy(enabled)
    still['surface']['reaction'] = 'Still'
    # Logical focus enables the hover path without activating a macOS window.
    preview = run('audition', 'peekfocus\nlooktab 1\nwait 250\nsettinghover LookTab(1)\nwait 300\nshot saved\n'
                  'settinghover Material(Enamel)\nwait 350\nassertframe Enamel Dither\nshot hovering\n'
                  'settinghover LookTab(1)\nwait 350\nassertframe Dither Dither\nshot restored', still)
    assert preview['surface'] == still['surface'], 'Hover saved frame changes'
    assert not same_edge('audition', 'saved', 'hovering'), 'Hover did not preview the window frame'
    assert same_edge('audition', 'saved', 'restored'), 'Leaving the card did not restore the frame'
    run('still', 'home\ncarapacefixture idle\nwait 100\ncarapacefixture work\nwait 500\n'
        'carapacestate quiet\nshot still-a\nwait 500\nshot still-b', still)
    assert same_edge('still', 'still-a', 'still-b', depth=extent), 'Still changed the material over time'
    reduced = copy.deepcopy(enabled)
    reduced['motion']['reduce'] = True
    run('reduced', 'home\ncarapacefixture idle\nwait 100\ncarapacefixture work\nwait 500\n'
        'carapacestate reduced\nshot reduced-a\nwait 500\ncarapacestate reduced\nshot reduced-b', reduced)
    assert same_edge('reduced', 'reduced-a', 'reduced-b', depth=extent), 'Reduced motion changed the material over time'

    real = copy.deepcopy(base)
    real['surface']['react_to']['attention'] = False
    run('real-shell', 'newshell\nwait 1200\nassertpane term\nkey q\nwait 250\ncarapacestate quiet\n'
        'key backspace\nline echo quiet\nwait 300\ncarapacestate quiet\nshot typing-off\nerase 10\n'
        'shell sleep 5\nwait 3100\n'
        'carapacestate active\nshot shell-working\nwait 6500\ncarapacestate quiet\nshot shell-settled', real)

    # The same seven materials render at both sizes and faces.
    for width in [1200, 480]:
        for face in ['paper', 'ink']:
            # A saved palette overrides NUS_MODE. Switch the actual Broadsheet
            # face while keeping the material, geometry and activity identical.
            visual = copy.deepcopy(still)
            visual['theme_mode'] = face
            visual['theme']['source_ink'] = face == 'ink'
            steps = ''
            for material in materials:
                steps += click(f'Material({material})') + 'settingsbounds\n'
                steps += f'shot settings-{material.lower()}\nhome\nwait 200\nshot frame-{material.lower()}\n'
            steps += click('Reaction(Subtle)') + 'settingseek ReactTo(Media, false)\nwait 150\nsettingsbounds\nshot activity-controls\n'
            steps += click('Shell(Stroke)') + 'settingsbounds\nshot frame-controls\n'
            run(f'visual-{width}-{face}', steps, visual, face=face, width=width)

print('Carapaces: native clicks, persistence, sources, reduced motion, real shell and visual captures passed.', flush=True)
