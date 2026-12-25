import contextlib
import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from tools.ci import format_scan  # noqa: E402

CHECK = ["rustfmt", "--config", "skip_children=true", "--edition", "2024", "--check"]


class PackageFilesTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)

    def write(self, *paths):
        for path in paths:
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            (self.root / path).write_text("")

    def files(self, workspace, outside=()):
        """package_files() of a workspace with the packages `workspace`,
        {folder: (edition, path dependencies, *target root files)};
        `outside` are packages it doesn't have as members."""
        def packages(folders):
            return json.dumps({"packages": [
                {"manifest_path": str(self.root / folder / "Cargo.toml"), "edition": edition,
                 "dependencies": [{"name": "serde"}, *({"path": str(self.root / path)} for path in paths)],
                 "targets": [{"src_path": str(self.root / path), "edition": edition} for path in targets]}
                for folder, (edition, paths, *targets) in folders.items()]})

        real = subprocess.check_output

        def check_output(command, **options):
            if command[0] != "cargo":
                return real(command, **options)
            folder = Path(command[-1]).parent.relative_to(self.root.resolve()).as_posix()
            return packages(workspace if folder == "." else {folder: outside[folder]})

        with mock.patch.object(format_scan.subprocess, "check_output", side_effect=check_output):
            return format_scan.package_files(self.root)

    def test_every_file_of_a_member_with_or_without_a_mod_line(self):
        self.write("crates/game/Cargo.toml", "crates/game/src/lib.rs", "crates/game/src/world/levels.rs",
                   "crates/game/tests/a.rs", "crates/game/notes.md", "xtask/Cargo.toml", "xtask/src/main.rs")
        subprocess.run(["git", "add", "crates/game/src/lib.rs"], cwd=self.root, check=True)  # the rest is new work
        self.assertEqual(self.files({"crates/game": ("2024", ["xtask"]), "xtask": ("2021", [])}), {
            "crates/game/src/lib.rs": "2024", "crates/game/src/world/levels.rs": "2024",
            "crates/game/tests/a.rs": "2024", "xtask/src/main.rs": "2021"})

    def test_a_local_dependency_outside_the_workspace_and_its_own(self):
        self.write("crates/game/Cargo.toml", "crates/game/src/lib.rs", "crates/game/fixture/Cargo.toml",
                   "crates/game/fixture/src/lib.rs", "shared/Cargo.toml", "shared/src/lib.rs")
        self.assertEqual(self.files({"crates/game": ("2024", ["crates/game/fixture"])},
                                    {"crates/game/fixture": ("2021", ["shared"]), "shared": ("2024", ["crates/game"])}),
                         {"crates/game/src/lib.rs": "2024", "crates/game/fixture/src/lib.rs": "2021",
                          "shared/src/lib.rs": "2024"})

    def test_a_target_whose_root_file_is_outside_its_package(self):
        self.write("crates/game/Cargo.toml", "crates/game/src/lib.rs", "shared/tool.rs", "shared/other.rs")
        self.assertEqual(self.files({"crates/game": ("2021", [], "crates/game/src/lib.rs", "shared/tool.rs")}),
                         {"crates/game/src/lib.rs": "2021", "shared/tool.rs": "2021"})

    def test_not_packages_outside_the_workspace_ignored_or_deleted_files(self):
        self.write("crates/game/Cargo.toml", "crates/game/src/lib.rs", "crates/game/src/gone.rs",
                   "crates/game/fixture/Cargo.toml", "crates/game/fixture/src/lib.rs",
                   "third_party/naga/Cargo.toml", "third_party/naga/src/lib.rs", "loose.rs",
                   "crates/game/target/out.rs")
        (self.root / ".gitignore").write_text("target/\n")
        subprocess.run(["git", "add", "-A"], cwd=self.root, check=True)
        (self.root / "crates/game/src/gone.rs").unlink()
        self.assertEqual(self.files({"crates/game": ("2024", [])}), {"crates/game/src/lib.rs": "2024"})


class CommandsTest(unittest.TestCase):
    def test_files_by_path_and_the_fixtures_of_packages_outside_the_workspace(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fixtures = ["crates/horizon-mod-api-gen/dispatch-tests/src/fixtures/a.rs",
                        "crates/horizon-mod-api-gen/dispatch-tests/src/fixtures/b/c.rs",
                        "crates/horizon-mod-wasm/wire-loopback/tests/wire_loopback/d.rs"]
            built = "crates/horizon-mod-wasm/tests/fixture/target/debug/build/generated.rs"
            for path in [*fixtures, built]:
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text("")
            self.assertEqual(format_scan.commands(root, {"crates/a.rs": "2024"}), [CHECK + ["crates/a.rs"] + fixtures])
            # Each edition has its own style, so its own command.
            self.assertEqual(format_scan.commands(root, {"crates/a.rs": "2021"}, fix=True),
                             [CHECK[:4] + ["2021", "crates/a.rs"], CHECK[:-1] + fixtures])

    def test_batches_hold_every_file_once_within_both_limits(self):
        for name in ("short", "a folder with spaces/" + "\U00010400" * 400):
            with self.subTest(name=name[:20]):
                files = [f"{name}/m{index:03}.rs" for index in range(format_scan.BATCH * 2 + 1)]
                batches = format_scan.commands(Path("/nowhere"), dict.fromkeys(files, "2024"))
                self.assertEqual([path for batch in batches for path in batch[len(CHECK):]], files)
                for batch in batches:
                    self.assertLessEqual(len(batch) - len(CHECK), format_scan.BATCH)
                    self.assertLess(format_scan.command_units(batch), 32_767)

    def test_a_path_over_the_budget_gets_a_command_of_its_own(self):
        files = ["a" * format_scan.COMMAND_BUDGET + ".rs", "b.rs"]
        self.assertEqual(format_scan.commands(Path("/nowhere"), dict.fromkeys(files, "2024")),
                         [CHECK + [file] for file in files])


class MainTest(unittest.TestCase):
    def scan(self, batches, results, *arguments):
        """main()'s status and output, with `results` ({command: (status, output)}) for the rustfmt runs."""
        def run(command, **options):
            status, output = results[tuple(command)]
            return mock.Mock(returncode=status, stdout=output)

        out = io.TextIOWrapper(io.BytesIO())
        with mock.patch.object(format_scan, "package_files", return_value={}), \
                mock.patch.object(format_scan, "commands", return_value=batches) as commands, \
                mock.patch.object(format_scan.subprocess, "run", side_effect=run), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
            status = format_scan.main(list(arguments))
        return status, out.buffer.getvalue().decode(), commands.call_args.kwargs["fix"]

    def test_every_batch_runs_and_any_failure_fails_the_scan(self):
        batches = [["a"], ["b"], ["c"]]
        self.assertEqual(self.scan(batches, {("a",): (1, b"Diff in a\n"), ("b",): (0, b""), ("c",): (1, b"Diff in c\n")}),
                         (1, "Diff in a\nDiff in c\n", False))
        self.assertEqual(self.scan(batches, {("a",): (0, b""), ("b",): (0, b""), ("c",): (0, b"")}, "--fix"),
                         (0, "", True))


if __name__ == "__main__":
    unittest.main()
