"""Pair native grid and label trials with the lipan-render 0.1.1 release."""

import argparse
import csv
import gzip
import hashlib
import json
import os
import platform
import random
import subprocess
import tempfile
from pathlib import Path
from statistics import median

RELEASE = "20fd1e12fbe4f7341b141dde2cfd66218a64d1bf"
ROOT = Path(__file__).resolve().parents[1]


def run(*args, cwd=ROOT, **kwargs):
    return subprocess.check_output(args, cwd=cwd, text=True, **kwargs).strip()


def build(path, revision, driver):
    # Distinct archives and target directories even for identical crate versions.
    path.mkdir()
    archive = subprocess.check_output(["git", "archive", revision], cwd=ROOT)
    subprocess.run(["tar", "-xf", "-"], cwd=path, input=archive, check=True)
    (path / "benches/grid.rs").write_text(driver)
    messages = run("cargo", "bench", "--locked", "--bench", "grid", "--no-run",
                   "--message-format=json-render-diagnostics", cwd=path,
                   env={**os.environ, "CARGO_TARGET_DIR": str(path / "target")})
    executable, = (m["executable"] for m in map(json.loads, messages.splitlines())
                   if m.get("executable") and m["target"]["name"] == "grid")
    return executable


def host():
    arch = platform.machine()
    rustc = run("rustc", "-Vv")
    rust_arch = "aarch64" if arch == "arm64" else arch
    if f"host: {rust_arch}-" not in rustc:
        raise SystemExit("use a native Rust toolchain")
    info = dict(os=platform.system(), kernel=platform.release(), arch=arch, rustc=rustc,
                cargo=run("cargo", "-V"), rustflags=os.getenv("RUSTFLAGS", ""))
    if platform.system() == "Linux":
        cpu = min(os.sched_getaffinity(0))
        os.sched_setaffinity(0, {cpu})
        fields = run("lscpu", env={**os.environ, "LC_ALL": "C"}).splitlines()
        info.update(cpu=cpu, processor=[line for line in fields if line.startswith(
            ("Model name:", "Vendor ID:", "CPU(s):", "Hypervisor vendor:"))])
        if os.access("/dev/shm", os.W_OK):
            os.environ["TMPDIR"] = "/dev/shm"
    elif platform.system() == "Darwin":
        if run("sysctl", "-in", "sysctl.proc_translated") == "1":
            raise SystemExit("run natively outside Rosetta")
        info.update(processor=run("sysctl", "machdep.cpu.brand_string", "hw.model", "hw.ncpu"))
    else:
        raise SystemExit("expected Linux or macOS")
    info["output"] = "shm" if os.getenv("TMPDIR") == "/dev/shm" else "system temp"
    return info


def verify(work, binaries, output):
    cases = {}
    for flags, expected in [([], 16), (["--labels"], 6)]:
        rows = list(csv.DictReader(run(binaries["base"], *flags).splitlines()))
        if len({row["case"] for row in rows}) != expected:
            raise ValueError(f"expected {expected} cases for {flags}")
        for row in rows:
            case = row["case"]
            traces = []
            for name, binary in binaries.items():
                target = work / name / case
                target.mkdir()
                run(binary, *flags, case, target)
                traces.append([(target / f"{i}.ans").read_bytes() for i in range(3)])
            if traces[0] != traces[1]:
                raise ValueError(f"ANSI mismatch for {case}")
            output[case] = [hashlib.sha256(data).hexdigest() for data in traces[0]]
            cases[case] = flags, int(row["samples"]), list(map(len, traces[0][1:]))
    return cases


def measure(results, binaries, cases, blocks):
    paired = {case: [] for case in cases}
    order = list(cases)
    rng = random.Random(47913)
    with gzip.open(results / "samples.csv.gz", "wt", newline="") as raw, \
            (results / "pairs.csv").open("w", newline="") as pairs:
        samples = csv.writer(raw)
        samples.writerow(["case", "block", "version", "sample", "ns", "bytes"])
        pair = csv.writer(pairs)
        pair.writerow(["case", "block", "first", "base_ns", "candidate_ns", "change_pct"])
        for block in range(blocks):
            rng.shuffle(order)
            versions = list(binaries) if block % 2 == 0 else list(reversed(binaries))
            for case in order:
                flags, count, lengths = cases[case]
                medians = {}
                for name in versions:
                    rows = run(binaries[name], *flags, "--raw", case).splitlines()
                    times, sizes = zip(*(map(int, row.split()) for row in rows))
                    if len(times) != count or list(sizes) != lengths * (count // 2):
                        raise ValueError(f"invalid timed samples for {case} {name}")
                    samples.writerows((case, block, name, i, t, sizes[i])
                                      for i, t in enumerate(times))
                    medians[name] = median(times)
                base, candidate = medians["base"], medians["candidate"]
                change = 100 * (candidate / base - 1)
                pair.writerow([case, block, next(iter(medians)), base, candidate, change])
                paired[case].append((base, candidate, change))
    with (results / "summary.csv").open("w", newline="") as f:
        summary = csv.writer(f)
        summary.writerow(["case", "base_ns", "candidate_ns", "paired_change_pct"])
        for case, values in paired.items():
            summary.writerow([case, *map(median, zip(*values))])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("results", type=Path, help="new directory for measurements")
    parser.add_argument("--blocks", type=int, default=8, help="even number of pairs per case")
    args = parser.parse_args()
    if args.blocks < 2 or args.blocks % 2:
        parser.error("--blocks must be positive and even")
    args.results.mkdir(parents=True)
    revisions = dict(base=RELEASE, candidate=run("git", "rev-parse", "HEAD"))
    driver = run("git", "show", "HEAD:benches/grid.rs") + "\n"
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        binaries = {name: build(work / name, sha, driver) for name, sha in revisions.items()}
        info = host()
        info.update(revisions=revisions, blocks=args.blocks,
                    driver_sha256=hashlib.sha256(driver.encode()).hexdigest())
        (args.results / "host.json").write_text(json.dumps(info, indent=2) + "\n")
        digests = {}
        cases = verify(work, binaries, digests)
        (args.results / "ansi.json").write_text(json.dumps(digests, indent=2) + "\n")
        measure(args.results, binaries, cases, args.blocks)
    print((args.results / "summary.csv").read_text())


if __name__ == "__main__":
    main()
