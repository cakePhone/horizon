"""Check self-mappings in Markdown prose and the gate's UTF-8 inputs."""
import os
from pathlib import Path
import subprocess
import sys
import unittest

from tests.hotspots_repo import Repo
from tools import check_rename_prose as gate


class SelfMappingCliTests(unittest.TestCase):
    def test_unicode_arrows_are_reported_under_a_non_utf8_locale(self):
        repo = Repo()
        self.addCleanup(repo.close)
        base = "Rename notes\n"
        repo.commit("main", {"tracked.md": base})
        repo.git("update-ref", "refs/remotes/origin/main", "HEAD")
        command = [sys.executable, "-X", "utf8=0", str(Path(gate.__file__).resolve())]
        env = dict(os.environ, LC_ALL="C", PYTHONCOERCECLOCALE="0", PYTHONIOENCODING="ascii")
        mapping = "`Foo` → `Foo`"
        for path, args, source in (("tracked.md", [], "diff"), ("notes.md", ["notes.md"], "notes.md")):
            with self.subTest(source=source):
                (repo.path / path).write_text(base + mapping + "\n", encoding="utf-8")
                result = subprocess.run(command + args, cwd=repo.path, env=env, capture_output=True, timeout=30)
                (repo.path / path).write_text(base, encoding="utf-8")
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertEqual(result.stderr.decode("utf-8").splitlines(),
                                 [f"{source}: self-mapping in rename prose: {mapping}"])


class SelfMappingBacktickTests(unittest.TestCase):
    def test_becomes_spellings(self):
        for text in ("Foo becomes Foo", "`Foo` becomes `Foo`",
                     "`Foo` becomes Foo", "Foo becomes `Foo`"):
            with self.subTest(text=text):
                self.assertTrue(gate.check(text), text)

    def test_arrow_spellings(self):
        for text in ("Foo -> Foo", "`Foo` -> `Foo`",
                     "`Foo` -> Foo", "Foo -> `Foo`"):
            with self.subTest(text=text):
                self.assertTrue(gate.check(text), text)

    def test_renamed_spellings(self):
        for text in ("renamed Foo to Foo", "renamed `Foo` to `Foo`",
                     "renamed `Foo` to Foo", "renamed Foo to `Foo`"):
            with self.subTest(text=text):
                self.assertTrue(gate.check(text), text)

    def test_pair_spellings(self):
        for text in ("`Foo` | `Foo`", "`Foo` | Foo", "Foo | `Foo`",
                     "rename `Foo` and `Foo`", "rename `Foo` and Foo"):
            with self.subTest(text=text):
                self.assertTrue(gate.check(text), text)

    def test_qualified_names(self):
        for text in ("Foo::Bar becomes Foo::Bar",
                     "`Foo::Bar` becomes Foo::Bar"):
            with self.subTest(text=text):
                self.assertTrue(gate.check(text), text)

    def test_unrelated_prose_is_accepted(self):
        for text in ("Foo becomes Bar", "`Foo` becomes `Bar`",
                     "Foo -> Bar", "renamed Foo to Bar",
                     "renamed `Foo` to `Bar`", "Foo | Bar",
                     "Foo becomes FooImpl", "FooBar becomes Foo",
                     "the Foo class was removed"):
            with self.subTest(text=text):
                self.assertEqual(gate.check(text), [], text)


if __name__ == '__main__':
    unittest.main()
