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

    def test_clean_parent_exit_does_not_leave_its_helper_alive(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            group = root / 'group'
            exe = root / 'fake-nus'
            exe.write_text('#!/bin/sh\necho $$ > "$GROUP"\n/bin/sleep 20 &\necho NUS_SHOT_BACKGROUND_V1 passed\n')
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


if __name__ == '__main__':
    unittest.main()
