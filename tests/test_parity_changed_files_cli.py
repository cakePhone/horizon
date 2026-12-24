#!/usr/bin/env python3
"""CLI coverage for path lists supplied to tools/parity.py."""
from contextlib import redirect_stdout
from io import StringIO
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parent.parent
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from tools import parity  # noqa: E402


class ChangedFilesCliTests(unittest.TestCase):
    def test_selects_recorded_dependency_from_native_path_lists(self):
        dependency = "tools/parity dependency.py"
        cases = (
            ("UTF-8 BOM", "\ufeff" + dependency + "\r\n", True),
            ("backslashes", dependency.replace("/", "\\") + "\r\n", os.name == "nt"),
        )
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "tools").mkdir()
            (root / "tools/test_example_parity.py").touch()
            state = root / "state.json"
            state.write_text(json.dumps({
                "harnesses": {"example": {"dependencies": [dependency]}},
                "hashes": {},
            }), encoding="utf-8")
            changes = root / "changed.txt"
            arguments = ["parity.py", "--changed-files", str(changes), "--list"]
            with mock.patch.multiple(parity, ROOT=root, STATE_DIR=root, STATE=state,
                                     SHARED=root / "shared", environment_key=lambda _: "fixture",
                                     exit_on_termination=lambda: None), mock.patch.object(sys, "argv", arguments):
                for name, contents, selected in cases:
                    with self.subTest(name=name), redirect_stdout(StringIO()) as output:
                        changes.write_bytes(contents.encode("utf-8"))
                        self.assertEqual(parity.main(), 0)
                        self.assertEqual("example" in output.getvalue().splitlines(), selected)

    def test_changed_files_cli_errors(self):
        """SubTest: missing file and directory paths give exit 2, no traceback."""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            invalid = root / "invalid.txt"
            invalid.write_bytes(b"\xff")
            test_cases = [
                ("missing", root / "missing.txt"),
                ("directory", root),
                ("invalid UTF-8", invalid),
            ]
            for name, path in test_cases:
                with self.subTest(name=name):
                    result = subprocess.run(
                        [sys.executable, str(ROOT / "tools" / "parity.py"),
                         "--changed-files", str(path), "--list"],
                        capture_output=True, text=True, timeout=30,
                        cwd=ROOT,
                    )
                    self.assertEqual(result.returncode, 2,
                                     f"{name}: expected exit 2, got {result.returncode}")
                    stderr = result.stderr
                    self.assertIn("error:", stderr,
                                  f"{name}: expected 'error:' in stderr, got: {stderr}")
                    self.assertNotIn("Traceback", stderr,
                                     f"{name}: no traceback allowed, got: {stderr}")
                    # The path should appear in the error message
                    self.assertIn(str(path), stderr,
                                  f"{name}: path {path} should appear in stderr")


if __name__ == "__main__":
    unittest.main()
