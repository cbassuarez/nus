import importlib.util
import os
from pathlib import Path
import signal
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock

spec = importlib.util.spec_from_file_location('runner', Path(__file__).parents[1] / 'run-background.py')
runner = importlib.util.module_from_spec(spec)
spec.loader.exec_module(runner)


@unittest.skipUnless(hasattr(os, 'killpg'), 'requires POSIX process groups')
class BackgroundRunnerTests(unittest.TestCase):
    @mock.patch.object(runner.time, 'monotonic', side_effect=range(0, 30, 5))
    @mock.patch.object(runner, 'signal_group', return_value=True)
    def test_stuck_group_is_reported(self, send, clock):
        self.assertFalse(runner.drain_group(123))
        self.assertEqual(send.call_args_list, [mock.call(123, s) for s in (0, signal.SIGTERM, signal.SIGKILL)])

    def test_first_run_leaves_setup_and_arrival_enabled_but_keeps_isolation(self):
        import json
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            exe = root / "check"
            exe.write_text('#!/bin/sh\nset -e\ntest ! -e profile/onboarded\ncp profile/settings.json "$COPY"\necho NUS_SHOT_BACKGROUND_V2 passed\n')
            exe.chmod(0o700)
            args = SimpleNamespace(out=root, size="800x600", mode="paper", timeout=5, first_run=True)
            copy = root / "settings.json"
            case = runner.run_case(exe, Path("setup.shot"), "wait 1", {"COPY": str(copy)}, args, root)
            self.assertEqual(case["status"], "PASS")
            behavior = json.loads(copy.read_text())["behavior"]
            self.assertNotIn("splash", behavior)
            self.assertFalse(behavior["hatch_background"])
            self.assertFalse(behavior["hatch_status"])
            self.assertEqual(behavior["keep_alive"], "Off")

    def test_runner_rejects_a_bundle_without_vault_isolation(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name).resolve()
            exe = root / "Contents/MacOS/nus"
            exe.parent.mkdir(parents=True)
            exe.write_bytes(b"NUS_SHOT_BACKGROUND_V1")
            with self.assertRaisesRegex(ValueError, "lacks"):
                runner.check_binary(root)
            exe.write_bytes(runner.MARKER)
            self.assertEqual(runner.check_binary(root), exe)

    def test_attempt_to_use_real_store_fails_even_if_script_passed(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            exe = root / "probe"
            exe.write_text('#!/bin/sh\ntouch profile/.vault-lock\necho NUS_SHOT_BACKGROUND_V2 passed\n')
            exe.chmod(0o700)
            args = SimpleNamespace(out=root, size="800x600", mode="paper", timeout=5)
            row = runner.run_case(exe, Path("vault.shot"), "wait 1", {}, args, root)
            self.assertEqual(row["status"], "VAULT_ISOLATION_FAILED")

    def test_clean_parent_exit_does_not_leave_its_helper_alive(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            group = root / 'group'
            exe = root / 'fake-nus'
            exe.write_text('#!/bin/sh\necho $$ > "$GROUP"\n/bin/sleep 20 &\necho NUS_SHOT_BACKGROUND_V2 passed\n')
            exe.chmod(0o700)
            args = SimpleNamespace(out=root, size='800x600', mode='paper', timeout=5)
            try:
                case = runner.run_case(exe, Path('helper.shot'), 'wait 1', {'GROUP': str(group)}, args, root)
                self.assertEqual(case['status'], 'PASS')
                with self.assertRaises(ProcessLookupError):
                    os.killpg(int(group.read_text()), 0)
            finally:
                if group.exists():
                    pgid = int(group.read_text())
                    self.assertGreater(pgid, 1)
                    self.assertNotEqual(pgid, os.getpgrp())
                    try:
                        os.killpg(pgid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass

    def test_unhandled_window_event_fails_before_or_after_completion(self):
        marker = "echo NUS_SHOT_BACKGROUND_V2 passed"
        error = "echo 'ERROR winit::platform_impl::macos::event_handler: tried to run event handler, but no handler was set' >&2"
        for lines in [(error, marker), (marker, error)]:
            with self.subTest(first=lines[0]), tempfile.TemporaryDirectory() as name:
                root = Path(name)
                exe = root / "probe"
                exe.write_text("#!/bin/sh\n" + "\n".join(lines) + "\n")
                exe.chmod(0o700)
                args = SimpleNamespace(out=root, size="800x600", mode="paper", timeout=5)
                row = runner.run_case(exe, Path("window.shot"), "wait 1", {}, args, root)
                self.assertEqual(row["status"], "EVENT_HANDLER_FAILED")


if __name__ == '__main__':
    unittest.main()
