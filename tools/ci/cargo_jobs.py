"""Print how many crates a self-hosted runner builds at once, given its usable CPUs and memory.

The runner's cgroup (v2, or v1) holds its CPU quota and memory limit. Each concurrent rustc may need
`--job-mib` of memory. Four stays the floor: the fixed cap these runners used before.

`--cap` applies the answer to the whole job, so no build or test inside it runs at the host's
size (`nproc` there reports every core of the host, not the runner's quota): it writes Cargo's
`build.jobs` into a config above the checkout, which every Cargo run under the checkout reads,
scripts' included, and exports `RUST_TEST_THREADS`, `CI_JOBS` and `CI_CPUS` for test harnesses.
A config file rather than `CARGO_BUILD_JOBS`: sccache hashes `CARGO_*` variables, and a job count
there would split the runners' compiler cache from the boxes'.
"""
import argparse
import os
import re
import sys
from pathlib import Path, PurePosixPath

FLOOR = 4
CGROUP_ROOT = Path("/sys/fs/cgroup")
PROC_CGROUP = Path("/proc/self/cgroup")
PROC_MOUNTINFO = Path("/proc/self/mountinfo")


def read(path: Path) -> str | None:
    """A cgroup file's value; None where this host has no such file (another cgroup layout, or none)."""
    try:
        return path.read_text().strip()
    except OSError:
        return None


def machine_cpus() -> int:
    """The host's own CPUs: its affinity mask where there is one (the Linux runners), else the count."""
    affinity = getattr(os, "sched_getaffinity", None)
    return len(affinity(0)) if affinity is not None else os.cpu_count() or 1


def machine_memory() -> int:
    """The host's physical memory in bytes; 0 where the host cannot say, so a cgroup
    memory file (or the jobs floor) is all that binds there."""
    sysconf = getattr(os, "sysconf", None)
    if sysconf is not None:
        return sysconf("SC_PHYS_PAGES") * sysconf("SC_PAGE_SIZE")
    if sys.platform == "win32":
        import ctypes

        class Status(ctypes.Structure):  # MEMORYSTATUSEX, as tools/perf_bench.py reads it
            _fields_ = [("dwLength", ctypes.c_uint32), ("dwMemoryLoad", ctypes.c_uint32)] + [
                (name, ctypes.c_uint64) for name in ("ullTotalPhys", "ullAvailPhys", "ullTotalPageFile",
                                                     "ullAvailPageFile", "ullTotalVirtual", "ullAvailVirtual",
                                                     "ullAvailExtendedVirtual")]

        status = Status(dwLength=ctypes.sizeof(Status))
        return status.ullTotalPhys if ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(status)) else 0
    return 0


def absolute_path(value: str) -> PurePosixPath | None:
    """Paths from procfs must be absolute and never escape their mount."""
    if not value.startswith("/") or value.startswith("//") or "\0" in value or any(
            part in (".", "..") for part in value.split("/")):
        return None
    return PurePosixPath(value)


def mount_path(value: str) -> PurePosixPath | None:
    # mountinfo escapes whitespace and literal backslashes; cgroup membership does not.
    value = re.sub(r"\\(040|011|012|134)", lambda match: chr(int(match[1], 8)), value)
    return absolute_path(value)


def accessible_directory(path: Path) -> bool:
    """An inaccessible cgroup mapping is not a usable directory."""
    try:
        return path.is_dir()
    except OSError:
        return False


def cgroup_v2_dirs() -> list[Path]:
    """The process's own cgroup and all visible ancestors, on its cgroup2 mount(s)."""
    try:
        # Keep spaces in cgroup names, unlike the scalar controller files.
        membership, mountinfo = PROC_CGROUP.read_text(), PROC_MOUNTINFO.read_text()
    except (OSError, UnicodeError):
        return []
    members = [line[3:] for line in membership.split("\n") if line.startswith("0::")]
    member = absolute_path(members[0]) if len(members) == 1 else None
    if member is None:
        return []
    exact, relative = [], []
    for line in mountinfo.split("\n"):
        before, separator, after = line.partition(" - ")
        fields, filesystem = before.split(), after.split()
        if not separator or len(fields) < 6 or not filesystem or filesystem[0] != "cgroup2":
            continue
        root, mount = mount_path(fields[3]), mount_path(fields[4])
        if root is None or mount is None:
            continue
        mount = Path(mount)
        if member.is_relative_to(root):
            leaf = mount / member.relative_to(root)
            if accessible_directory(leaf):
                exact.append((leaf, mount))
        elif mount == CGROUP_ROOT:
            # A cgroup namespace can report membership relative to its main mount root.
            # Don't guess that a bind mount of an unrelated subtree is our cgroup.
            leaf = mount / member.relative_to("/")
            if accessible_directory(leaf):
                relative.append((leaf, mount))
    relative = list(dict.fromkeys(relative))
    matches = exact or (relative if len(relative) == 1 else [])
    directories = []
    for leaf, mount in matches:
        while True:
            directories.append(leaf)
            if leaf == mount:
                break
            leaf = leaf.parent
    return list(dict.fromkeys(directories))


def limits(cgroup: Path | None = None) -> tuple[int, int]:
    """The runner's available CPUs and memory, bounded by its cgroup limits (v2, else v1).

    A quota limits CPU time and cannot grant more CPUs than the process can run on. Without a
    cgroup limit, use the machine's CPU affinity and physical memory. The default discovers Linux
    cgroup v2 membership and honors tighter visible ancestors; an explicit directory is read as-is.
    """
    directories = ([cgroup] if cgroup is not None else
                   (cgroup_v2_dirs() if sys.platform == "linux" else []) or [CGROUP_ROOT])
    cpus = machine_cpus()
    total = machine_memory() or None
    v1 = cgroup if cgroup is not None else CGROUP_ROOT
    cpu_v2 = memory_v2 = False
    for directory in directories:
        v2 = read(directory / "cpu.max")
        if v2 is not None:
            cpu_v2 = True
            quota, period = v2.split()
            if quota != "max":
                cpus = min(cpus, max(1, int(quota) // int(period)))
        memory = read(directory / "memory.max")
        if memory:
            memory_v2 = True
            if memory != "max":
                total = int(memory) if total is None else min(total, int(memory))
    # Hybrid layouts may mount a v2 hierarchy without one or both controllers.
    # Fall back to the original v1 controller paths only when the v2 controller was absent.
    if not cpu_v2:
        quota, period = read(v1 / "cpu/cpu.cfs_quota_us"), read(v1 / "cpu/cpu.cfs_period_us")
        if quota is not None and period is not None and int(quota) > 0:
            cpus = min(cpus, max(1, int(quota) // int(period)))
    if not memory_v2:
        memory = read(v1 / "memory/memory.limit_in_bytes")
        # cgroup v1 writes "no limit" as a huge number; it cannot grant more than the machine has.
        # An unknown host memory (None) lets the first numeric cgroup limit stand alone.
        if memory is not None and memory != "max":
            total = int(memory) if total is None else min(total, int(memory))
    return cpus, 0 if total is None else total


def jobs(cpus: int, memory: int, job_mib: int) -> int:
    """The CPU quota bounded by memory, never below the floor. `job_mib` is the memory one
    concurrent rustc may need, so it must be a positive number of MiB."""
    if job_mib <= 0:
        raise ValueError(f"job_mib must be positive, got {job_mib}")
    return max(FLOOR, min(cpus, memory // (job_mib << 20)))


def cap(chosen: int, cpus: int, workspace: Path, env_file: Path) -> None:
    """Make `chosen` every Cargo run's job count under `workspace`, and `cpus` its test threads."""
    config = workspace.parent / ".cargo/config.toml"
    config.parent.mkdir(parents=True, exist_ok=True)
    config.write_text(f"# Written by tools/ci/cargo_jobs.py --cap for this job only.\n[build]\njobs = {chosen}\n")
    with env_file.open("a") as env:
        env.write(f"RUST_TEST_THREADS={cpus}\nCI_JOBS={chosen}\nCI_CPUS={cpus}\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--job-mib", type=int, required=True, help="memory one concurrent rustc may need")
    parser.add_argument("--cgroup", type=Path, help="read this cgroup directory instead of discovering the runner's")
    parser.add_argument("--cap", action="store_true", help="apply the answer to every build and test of this job")
    args = parser.parse_args()
    if args.job_mib <= 0:
        parser.error(f"--job-mib must be positive, got {args.job_mib}")
    cpus, memory = limits(args.cgroup)
    chosen = jobs(cpus, memory, args.job_mib)
    if args.cap:
        cap(chosen, cpus, Path(os.environ["GITHUB_WORKSPACE"]), Path(os.environ["GITHUB_ENV"]))
    print(f"runner cpus={cpus} memory_mib={memory >> 20} job_mib={args.job_mib} jobs={chosen}", file=sys.stderr)
    print(chosen)
