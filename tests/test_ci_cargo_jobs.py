"""Build parallelism: a self-hosted runner's CPU quota within its memory, fixed elsewhere."""
import importlib.util
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]

spec = importlib.util.spec_from_file_location("cargo_jobs", ROOT / "tools/ci/cargo_jobs.py")
cargo_jobs = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cargo_jobs)
GIB = 1 << 30


class CargoJobsTests(unittest.TestCase):
    def test_cpu_quota_bounded_by_memory_with_a_floor_of_four(self):
        cases = [
            ((8, 16 * GIB, 3072), 5),  # an 8-CPU, 16 GiB runner: memory, not its CPUs, binds
            ((8, 16 * GIB, 4096), 4),
            ((16, 64 * GIB, 3072), 16),  # CPUs bind
            ((2, 4 * GIB, 3072), 4),  # never below the old fixed cap
        ]
        for args, expected in cases:
            with self.subTest(args=args):
                self.assertEqual(cargo_jobs.jobs(*args), expected)

    def test_limits_read_the_runner_cgroup(self):
        # The host expectations are computed here, not by the helpers under test: a helper
        # returning 0 or a wrong count must fail these cases, not move the goalposts with it.
        affinity = getattr(os, "sched_getaffinity", None)
        machine_cpus = len(affinity(0)) if affinity is not None else os.cpu_count() or 1
        sysconf = getattr(os, "sysconf", None)
        if sysconf is not None:
            machine_memory = sysconf("SC_PHYS_PAGES") * sysconf("SC_PAGE_SIZE")
        else:
            import ctypes

            class Status(ctypes.Structure):  # MEMORYSTATUSEX, read independently of cargo_jobs
                _fields_ = [("dwLength", ctypes.c_uint32), ("dwMemoryLoad", ctypes.c_uint32)] + [
                    (name, ctypes.c_uint64) for name in ("ullTotalPhys", "ullAvailPhys", "ullTotalPageFile",
                                                         "ullAvailPageFile", "ullTotalVirtual", "ullAvailVirtual",
                                                         "ullAvailExtendedVirtual")]

            status = Status(dwLength=ctypes.sizeof(Status))
            machine_memory = status.ullTotalPhys if ctypes.windll.kernel32.GlobalMemoryStatusEx(
                ctypes.byref(status)) else 0
        small = min(machine_memory, 16 * GIB)
        high_quota = (machine_cpus + 2) * 100000
        cases = [
            # (files under the cgroup root, expected (cpus, memory))
            ({"cpu.max": "750000 100000\n", "memory.max": f"{small}\n"}, (min(machine_cpus, 7), small)),
            ({"cpu.max": f"{high_quota} 100000\n", "memory.max": f"{small}\n"}, (machine_cpus, small)),
            ({"cpu.max": "max 100000\n", "memory.max": "max\n"}, (machine_cpus, machine_memory)),  # v2, no limit
            ({"cpu/cpu.cfs_quota_us": "200000\n", "cpu/cpu.cfs_period_us": "100000\n",
              "memory/memory.limit_in_bytes": f"{small}\n"}, (min(machine_cpus, 2), small)),
            ({"cpu/cpu.cfs_quota_us": f"{high_quota}\n", "cpu/cpu.cfs_period_us": "100000\n",
              "memory/memory.limit_in_bytes": f"{small}\n"}, (machine_cpus, small)),
            ({"cpu/cpu.cfs_quota_us": "-1\n", "cpu/cpu.cfs_period_us": "100000\n",
              "memory/memory.limit_in_bytes": "9223372036854771712\n"}, (machine_cpus, machine_memory)),  # v1, none
            ({}, (machine_cpus, machine_memory)),  # no cgroup files: a GitHub-hosted job's root cgroup
        ]
        for files, expected in cases:
            with self.subTest(files=sorted(files)), tempfile.TemporaryDirectory() as directory:
                cgroup = Path(directory)
                for name, text in files.items():
                    (cgroup / name).parent.mkdir(parents=True, exist_ok=True)
                    (cgroup / name).write_text(text)
                self.assertEqual(cargo_jobs.limits(cgroup), expected)
                result = subprocess.run([sys.executable, ROOT / "tools/ci/cargo_jobs.py", "--job-mib", "3072",
                                         "--cgroup", cgroup], capture_output=True, text=True, check=True)
                self.assertIn(f"runner cpus={expected[0]} ", result.stderr)
                self.assertEqual(int(result.stdout), cargo_jobs.jobs(*expected, 3072))

    @unittest.skipUnless(sys.platform == "linux", "cgroup v2 is Linux-only")
    def test_default_cgroup_limits_use_membership_and_visible_ancestors(self):
        for mount_root, member in (("/", "/slice/job"), ("/container", "/container/slice/job"),
                                   ("/container", "/slice/job")):
            with self.subTest(mount_root=mount_root, member=member), tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                mount = root / "cgroup mount"
                leaf = mount / "slice/job"
                leaf.mkdir(parents=True)
                (mount / "cpu.max").write_text("800000 100000")
                (mount / "memory.max").write_text(str(8 * GIB))
                (leaf.parent / "cpu.max").write_text("200000 100000")
                (leaf.parent / "memory.max").write_text(str(4 * GIB))
                (leaf / "cpu.max").write_text("400000 100000")
                (leaf / "memory.max").write_text(str(2 * GIB))
                proc = root / "cgroup"
                proc.write_text(f"0::{member}\n")
                info = root / "mountinfo"
                escaped = str(mount).replace(" ", r"\040")
                info.write_text(f"11 1 0:42 {mount_root} {escaped} rw - cgroup2 cgroup rw\n")
                with mock.patch.object(cargo_jobs, "CGROUP_ROOT", mount, create=True), \
                        mock.patch.object(cargo_jobs, "PROC_CGROUP", proc, create=True), \
                        mock.patch.object(cargo_jobs, "PROC_MOUNTINFO", info, create=True), \
                        mock.patch.object(cargo_jobs, "machine_cpus", return_value=12), \
                        mock.patch.object(cargo_jobs, "machine_memory", return_value=32 * GIB):
                    self.assertEqual(cargo_jobs.limits(), (2, 2 * GIB))
                    # An explicitly provided cgroup means precisely that directory.
                    self.assertEqual(cargo_jobs.limits(leaf), (4, 2 * GIB))
                    (leaf / "cpu.max").write_text("100000 100000")
                    (leaf / "memory.max").write_text("max")
                    self.assertEqual(cargo_jobs.limits(), (1, 4 * GIB))

    @unittest.skipUnless(sys.platform == "linux", "cgroup v2 is Linux-only")
    def test_default_cgroup_root_and_unbounded_namespace(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            mount = root / "cgroup2"
            mount.mkdir()
            (mount / "cpu.max").write_text("100000 100000")
            (mount / "memory.max").write_text(str(GIB))
            proc = root / "cgroup"
            proc.write_text("0::/\n")
            info = root / "mountinfo"
            info.write_text(f"11 1 0:42 /container {mount} rw - cgroup2 cgroup rw\n")
            with mock.patch.object(cargo_jobs, "CGROUP_ROOT", mount, create=True), \
                    mock.patch.object(cargo_jobs, "PROC_CGROUP", proc, create=True), \
                    mock.patch.object(cargo_jobs, "PROC_MOUNTINFO", info, create=True), \
                    mock.patch.object(cargo_jobs, "machine_cpus", return_value=12), \
                    mock.patch.object(cargo_jobs, "machine_memory", return_value=32 * GIB):
                self.assertEqual(cargo_jobs.limits(), (1, GIB))
                (mount / "cpu.max").write_text("max 100000")
                (mount / "memory.max").write_text("max")
                self.assertEqual(cargo_jobs.limits(), (12, 32 * GIB))

    @unittest.skipUnless(sys.platform == "linux", "cgroup v2 is Linux-only")
    def test_default_cgroup_ignores_unrelated_mount_and_preserves_name_spaces(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            mount = root / "cgroup2"
            leaf = mount / "slice/job "
            leaf.mkdir(parents=True)
            (leaf / "cpu.max").write_text("200000 100000")
            (leaf / "memory.max").write_text(str(2 * GIB))
            unrelated = root / "other"
            (unrelated / "slice/job ").mkdir(parents=True)
            (unrelated / "slice/job " / "cpu.max").write_text("100000 100000")
            (unrelated / "slice/job " / "memory.max").write_text(str(GIB))
            proc = root / "cgroup"
            proc.write_text("0::/slice/job \n")
            info = root / "mountinfo"
            info.write_text(f"11 1 0:42 / {mount} rw - cgroup2 cgroup rw\n"
                            f"12 1 0:42 /unrelated {unrelated} rw - cgroup2 cgroup rw\n")
            with mock.patch.object(cargo_jobs, "CGROUP_ROOT", mount, create=True), \
                    mock.patch.object(cargo_jobs, "PROC_CGROUP", proc, create=True), \
                    mock.patch.object(cargo_jobs, "PROC_MOUNTINFO", info, create=True), \
                    mock.patch.object(cargo_jobs, "machine_cpus", return_value=12), \
                    mock.patch.object(cargo_jobs, "machine_memory", return_value=32 * GIB):
                self.assertEqual(cargo_jobs.limits(), (2, 2 * GIB))

    @unittest.skipUnless(sys.platform == "linux", "cgroup v2 is Linux-only")
    def test_malformed_membership_or_mountinfo_uses_safe_default(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            fallback = root / "default"
            fallback.mkdir()
            (fallback / "cpu.max").write_text("300000 100000")
            (fallback / "memory.max").write_text(str(3 * GIB))
            # Escaping the mount would incorrectly select these tighter files.
            (root / "cpu.max").write_text("100000 100000")
            (root / "memory.max").write_text(str(GIB))
            proc = root / "cgroup"
            info = root / "mountinfo"
            with mock.patch.object(cargo_jobs, "CGROUP_ROOT", fallback, create=True), \
                    mock.patch.object(cargo_jobs, "PROC_CGROUP", proc, create=True), \
                    mock.patch.object(cargo_jobs, "PROC_MOUNTINFO", info, create=True), \
                    mock.patch.object(cargo_jobs, "machine_cpus", return_value=12), \
                    mock.patch.object(cargo_jobs, "machine_memory", return_value=32 * GIB):
                for member, mount_line in (
                    ("0::/../\n", f"11 1 0:42 / {fallback} rw - cgroup2 cgroup rw"),
                    ("0::relative\n", f"11 1 0:42 / {fallback} rw - cgroup2 cgroup rw"),
                    ("0::/\n", f"11 1 0:42 / {fallback}/.. rw - cgroup2 cgroup rw"),
                    ("0::/\n", "malformed mountinfo"),
                    ("2:cpu:/old\n", "no cgroup2"),
                ):
                    with self.subTest(member=member, mount_line=mount_line):
                        proc.write_text(member)
                        info.write_text(mount_line)
                        self.assertEqual(cargo_jobs.limits(), (3, 3 * GIB))
                proc.unlink()
                info.unlink()
                self.assertEqual(cargo_jobs.limits(), (3, 3 * GIB))

    @unittest.skipUnless(sys.platform == "linux", "cgroup v2 is Linux-only")
    def test_hybrid_cgroup_falls_back_to_v1_for_absent_controllers(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            mount = root / "cgroup"
            unified = mount / "unified"
            unified.mkdir(parents=True)
            (mount / "cpu").mkdir()
            (mount / "memory").mkdir()
            (mount / "cpu/cpu.cfs_quota_us").write_text("200000")
            (mount / "cpu/cpu.cfs_period_us").write_text("100000")
            (mount / "memory/memory.limit_in_bytes").write_text(str(2 * GIB))
            proc = root / "cgroup-membership"
            proc.write_text("0::/\n2:cpu:/\n3:memory:/\n")
            info = root / "mountinfo"
            info.write_text(f"11 1 0:42 / {unified} rw - cgroup2 cgroup rw\n")
            with mock.patch.object(cargo_jobs, "CGROUP_ROOT", mount), \
                    mock.patch.object(cargo_jobs, "PROC_CGROUP", proc), \
                    mock.patch.object(cargo_jobs, "PROC_MOUNTINFO", info), \
                    mock.patch.object(cargo_jobs, "machine_cpus", return_value=12), \
                    mock.patch.object(cargo_jobs, "machine_memory", return_value=32 * GIB):
                for cpu, memory, expected in (
                    (False, False, (2, 2 * GIB)),
                    (True, False, (3, 2 * GIB)),
                    (False, True, (2, 4 * GIB)),
                    (True, True, (3, 4 * GIB)),
                ):
                    with self.subTest(cpu=cpu, memory=memory):
                        for name, present, value in (("cpu.max", cpu, "300000 100000"),
                                                     ("memory.max", memory, str(4 * GIB))):
                            path = unified / name
                            if present:
                                path.write_text(value)
                            else:
                                path.unlink(missing_ok=True)
                        self.assertEqual(cargo_jobs.limits(), expected)
                (unified / "cpu.max").write_text("max 100000")
                (unified / "memory.max").write_text("max")
                self.assertEqual(cargo_jobs.limits(), (12, 32 * GIB))
                self.assertEqual(cargo_jobs.limits(mount), (2, 2 * GIB))
                self.assertEqual(cargo_jobs.limits(unified), (12, 32 * GIB))

    @unittest.skipUnless(sys.platform == "linux", "cgroup v2 is Linux-only")
    def test_inaccessible_cgroup_directory_uses_root_fallback(self):
        for mount_root, member in (("/", "/slice/job"), ("/container", "/slice/job")):
            with self.subTest(mount_root=mount_root), tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                mount = root / "cgroup"
                leaf = mount / "slice/job"
                leaf.mkdir(parents=True)
                (mount / "cpu.max").write_text("300000 100000")
                (mount / "memory.max").write_text(str(3 * GIB))
                proc = root / "cgroup-membership"
                proc.write_text(f"0::{member}\n")
                info = root / "mountinfo"
                info.write_text(f"11 1 0:42 {mount_root} {mount} rw - cgroup2 cgroup rw\n")
                is_dir = Path.is_dir

                def checked_is_dir(path):
                    if path == leaf:
                        raise PermissionError("cgroup ancestor denies search")
                    return is_dir(path)

                with mock.patch.object(cargo_jobs, "CGROUP_ROOT", mount), \
                        mock.patch.object(cargo_jobs, "PROC_CGROUP", proc), \
                        mock.patch.object(cargo_jobs, "PROC_MOUNTINFO", info), \
                        mock.patch.object(cargo_jobs, "machine_cpus", return_value=12), \
                        mock.patch.object(cargo_jobs, "machine_memory", return_value=32 * GIB), \
                        mock.patch.object(Path, "is_dir", checked_is_dir):
                    self.assertEqual(cargo_jobs.limits(), (3, 3 * GIB))

    @unittest.skipUnless(sys.platform == "linux", "cgroup v2 is Linux-only")
    def test_zero_memory_limit_is_not_unknown_host_memory(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            mount = root / "cgroup"
            leaf = mount / "slice/job"
            leaf.mkdir(parents=True)
            (mount / "memory.max").write_text(str(4 * GIB))
            (leaf.parent / "memory.max").write_text(str(2 * GIB))
            proc = root / "cgroup-membership"
            proc.write_text("0::/slice/job\n")
            info = root / "mountinfo"
            info.write_text(f"11 1 0:42 / {mount} rw - cgroup2 cgroup rw\n")
            with mock.patch.object(cargo_jobs, "CGROUP_ROOT", mount), \
                    mock.patch.object(cargo_jobs, "PROC_CGROUP", proc), \
                    mock.patch.object(cargo_jobs, "PROC_MOUNTINFO", info), \
                    mock.patch.object(cargo_jobs, "machine_cpus", return_value=12), \
                    mock.patch.object(cargo_jobs, "machine_memory") as memory:
                for host in (32 * GIB, 0):
                    with self.subTest(host=host):
                        memory.return_value = host
                        (leaf / "memory.max").write_text("0")
                        self.assertEqual(cargo_jobs.limits(), (12, 0))
                        self.assertEqual(cargo_jobs.limits(leaf), (12, 0))
                        (leaf / "memory.max").write_text("max")
                        self.assertEqual(cargo_jobs.limits(), (12, 2 * GIB))
                (mount / "memory.max").write_text("max")
                (leaf.parent / "memory.max").write_text("max")
                memory.return_value = 0
                self.assertEqual(cargo_jobs.limits(), (12, 0))

    def test_machine_limits_without_affinity_or_sysconf(self):
        # A host with neither (Windows): cpu_count and the Windows RAM readout stand in,
        # so limits() answers off Linux runners too instead of raising AttributeError.
        with mock.patch.object(os, "sched_getaffinity", None, create=True), \
                mock.patch.object(os, "sysconf", None, create=True):
            self.assertEqual(cargo_jobs.machine_cpus(), os.cpu_count() or 1)
            memory = cargo_jobs.machine_memory()
        if sys.platform == "win32":
            self.assertGreater(memory, 0)
        else:
            self.assertEqual(memory, 0)
        # limits() treats a 0 machine_memory as unknown: a numeric cgroup limit then stands
        # alone; a known host total still caps it.
        with tempfile.TemporaryDirectory() as directory:
            cgroup = Path(directory)
            (cgroup / "memory.max").write_text(f"{8 * GIB}\n")
            with mock.patch.object(cargo_jobs, "machine_memory", return_value=0):
                self.assertEqual(cargo_jobs.limits(cgroup)[1], 8 * GIB)
            with mock.patch.object(cargo_jobs, "machine_memory", return_value=4 * GIB):
                self.assertEqual(cargo_jobs.limits(cgroup)[1], 4 * GIB)

    def test_cap_bounds_every_cargo_run_and_test_harness_of_the_job(self):
        with tempfile.TemporaryDirectory() as directory:
            workspace = Path(directory) / "work/repo"
            workspace.mkdir(parents=True)
            env = Path(directory) / "env"
            env.write_text("")
            cargo_jobs.cap(5, 8, workspace, env)
            config = (workspace.parent / ".cargo/config.toml").read_text()
            self.assertIn("[build]\njobs = 5\n", config)
            self.assertEqual(env.read_text(), "RUST_TEST_THREADS=8\nCI_JOBS=5\nCI_CPUS=8\n")


if __name__ == "__main__":
    unittest.main()
