#!/usr/bin/env python3
"""Run trusted NUS .shot files without activating a macOS window.

python3 scripts/run-background.py --preflight tests/*.shot
python3 scripts/run-background.py --app dist/nus.app --out evidence tests/*.shot
Use --build instead of --app for a disposable debug build. In a script,
`tab {fixture}/form.html` resolves relative to that script's directory.
An explicit window-dependent step skips the whole batch with status 77.
"""
import argparse
import json
import mmap
import os
from pathlib import Path
import plistlib
import re
import signal
import subprocess
import sys
import tempfile
import time

MARKER = b"NUS_SHOT_BACKGROUND_V1"
WINDOW = set("""foreground background nativewindow nativedevtools assertkeywindow
    trafficpress trafficfullscreen trafficstate pipforeground fullscreen minimize
    dockattention pickavatar newwindow menutray""".split())


def needs_window(line):
    parts = line.lower().split()
    while parts[:1] == ["at"]:
        parts = parts[2:]
    if not parts or parts[0].startswith("#"):
        return False
    verb, args = parts[0], "".join(parts[1:])
    if verb == "appmenu":
        return True
    if verb in {"key", "keys", "hatchkey", "littlekey"}:
        chord = set(args.replace("super", "cmd").replace("control", "ctrl").split("+"))
        return "f11" in chord or ("cmd" in chord and ("m" in chord or "n" in chord or {"ctrl", "f"} <= chord))
    return verb in WINDOW


def check_binary(app):
    exe = app / "Contents/MacOS/nus"
    if not exe.is_file() or exe.resolve() != exe or not exe.stat().st_size:
        raise ValueError(f"Missing or invalid NUS executable at {exe}")
    with exe.open("rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as data:
        if data.find(MARKER) < 0:
            raise ValueError(f"{exe} lacks {MARKER.decode()}. Rebuild with --build.")
    return exe


def prepare(app, root, env):
    if app is None:
        app = root / "build.app"
        build = Path(__file__).resolve().with_name("bundle-mac.sh")
        subprocess.run([build, "--debug"], check=True, cwd=build.parent.parent,
                       env=dict(env, NUS_BUNDLE_OUT=str(app), NUS_BUNDLE_SKIP_REGISTER="1", NUS_SIGN_IDENTITY="-"))
    check_binary(app)
    clone = root / "nus.app"
    subprocess.run(["/bin/cp", "-cR", app, clone], check=True, env=env)
    info = clone / "Contents/Info.plist"
    if info.resolve() != info:
        raise ValueError(f"Unexpected symlink at {info}")
    meta = plistlib.loads(info.read_bytes())
    meta.update(LSBackgroundOnly=True, CFBundleIdentifier="dev.nus.background-check")
    for key in ("LSUIElement", "CFBundleDocumentTypes", "CFBundleURLTypes",
                "UTImportedTypeDeclarations", "UTExportedTypeDeclarations"):
        meta.pop(key, None)
    info.write_bytes(plistlib.dumps(meta))
    subprocess.run(["/usr/bin/codesign", "--force", "--sign", "-", clone], check=True, env=env)
    subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", clone], check=True, env=env)
    return check_binary(clone)


def signal_group(pgid, sig):
    while True:
        try:
            os.killpg(pgid, sig)
            return True
        except ProcessLookupError:
            return False
        except InterruptedError:
            continue


def drain_group(pgid):
    # The app can exit normally while CEF helpers still have the disposable
    # profile open. Only signal this case's private start_new_session group.
    for sig, grace in ((0, 3.0), (signal.SIGTERM, 0.5), (signal.SIGKILL, 1.0)):
        if not signal_group(pgid, sig):
            return True
        deadline = time.monotonic() + grace
        while time.monotonic() < deadline:
            time.sleep(0.05)
            if not signal_group(pgid, 0):
                return True
    return False


def run_case(exe, path, text, env, args, root):
    evidence = Path(tempfile.mkdtemp(prefix=path.stem + "-", dir=args.out))
    screens = evidence / "screens"
    screens.mkdir()
    log = evidence / "run.log"
    started = time.monotonic()
    status = "FAIL"
    with tempfile.TemporaryDirectory(dir=root, prefix="case-") as name:
        case = Path(name)
        profile = case / "profile"
        profile.mkdir()
        (profile / "onboarded").write_text("skip")
        # A held shell can outlive the checker and keep writing to a deleted
        # test profile. Only the temporary profile opts out of Keep Alive.
        prefs = dict(behavior=dict(splash="None", hatch_status=False, hatch_background=False, keep_alive="Off"))
        (profile / "settings.json").write_text(json.dumps(prefs))
        script = case / "check.shot"
        script.write_text(text, encoding="utf-8")
        child = dict(env, NUS_SHOT_BACKGROUND="1", NUS_SHOT_DIR=name, NUS_SHOT=str(script),
                     NUS_SHOT_OUT=str(screens), NUS_SHOT_SIZE=args.size, NUS_MODE=args.mode)
        with log.open("wb") as stream, subprocess.Popen([exe], cwd=case, env=child, start_new_session=True,
                stdin=subprocess.DEVNULL, stdout=stream, stderr=subprocess.STDOUT) as proc:
            try:
                proc.wait(timeout=args.timeout)
            except subprocess.TimeoutExpired:
                status = "TIMEOUT"
            finally:
                if proc.poll() is None:
                    signal_group(proc.pid, signal.SIGKILL)
                    proc.wait()
                drained = drain_group(proc.pid)
    output = log.read_bytes()
    if not drained:
        status = "CLEANUP_FAILED"
    elif status != "TIMEOUT" and proc.returncode == 77:
        status = "NEEDS_WINDOW"
    elif status != "TIMEOUT" and proc.returncode == 0 and b"panicked" not in output and b"shot: unknown step" not in output:
        status = "PASS" if MARKER + b" passed" in output else "MISSING_COMPLETION"
    print(status, path, log, flush=True)
    return dict(shot=str(path), status=status, exit=proc.returncode, log=str(log),
                screens=str(screens), seconds=round(time.monotonic() - started, 2))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source = p.add_mutually_exclusive_group()
    source.add_argument("--app", type=Path)
    source.add_argument("--build", action="store_true")
    p.add_argument("--preflight", action="store_true")
    p.add_argument("--out", type=Path)
    p.add_argument("--timeout", type=int, default=90)
    p.add_argument("--size", default="1200x850")
    p.add_argument("--mode", choices=("paper", "ink"), default="paper")
    p.add_argument("shots", nargs="+", type=Path)
    args = p.parse_args()
    if not (args.app or args.build or args.preflight):
        p.error("supply --app or --build")
    if args.timeout <= 0 or not re.fullmatch(r"[1-9]\d*x[1-9]\d*", args.size):
        p.error("use a positive timeout and size such as 1200x850")
    cases, blocked = [], False
    for shot in args.shots:
        path = shot.resolve()
        text = path.read_text(encoding="utf-8").replace("{fixture}", path.parent.as_uri())
        if not any(line.strip() and not line.lstrip().startswith("#") for line in text.splitlines()):
            raise ValueError(f"Empty script {path}")
        for n, line in enumerate(text.splitlines(), 1):
            if needs_window(line):
                print(f"NEEDS_WINDOW {path}:{n} {line.strip()}")
                blocked = True
        cases.append((path, text))
    if blocked:
        return 77
    app = args.app.resolve() if args.app else None
    if args.preflight:
        if app:
            check_binary(app)
        print(f"Preflight passed for {len(cases)} script(s)")
        return 0
    if sys.platform != "darwin":
        p.error("native runs require macOS")
    args.out = args.out.resolve() if args.out else Path(tempfile.mkdtemp(prefix="nus-evidence-"))
    if app and (args.out == app or app in args.out.parents):
        p.error("choose an evidence directory outside the input bundle")
    args.out.mkdir(parents=True, exist_ok=True)
    print("Evidence", args.out, flush=True)
    env = {k: v for k, v in os.environ.items() if not k.startswith("NUS_")}
    env["CI"] = "1"
    results = []
    with tempfile.TemporaryDirectory(prefix="nus-background-") as name:
        root = Path(name).resolve()
        exe = prepare(app, root, env)
        for path, text in cases:
            results.append(run_case(exe, path, text, env, args, root))
            (args.out / "report.json").write_text(json.dumps(results, indent=2) + "\n")
            if results[-1]["status"] == "NEEDS_WINDOW":
                return 77
    return int(any(case["status"] != "PASS" for case in results))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"FAIL {error}")
