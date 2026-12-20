"""Check the rotation and report process medians and paired time changes."""

import csv
from collections import defaultdict
from pathlib import Path
from statistics import median

ROOT = Path(__file__).resolve().parent


def read(name):
    with (ROOT / name).open(newline="", encoding="utf-8") as source:
        yield from csv.DictReader(source)


def rotation(rows, count, repeats=1):
    assert sorted(int(r["block"]) for r in rows) == list(range(count * repeats))
    assert sorted(int(r["position"]) for r in rows) == sorted(list(range(count)) * repeats)
    return [float(r["median_ns"]) / 1000 for r in sorted(rows, key=lambda x: int(x["block"]))]


def change(after, before):
    return median(100 * (y / x - 1) for x, y in zip(before, after, strict=True))


def grids(prefix=""):
    confirmation = prefix == "confirmation/"
    verified = {(r["case"], r["engine"]): r for r in read(prefix + "replay.csv")}
    trials = defaultdict(lambda: defaultdict(list))
    for row in read(prefix + "grids.csv"):
        key = row["case"], row["engine"]
        assert all(row[k] == verified[key][k] for k in ("forward", "reverse"))
        trials[key[0]][key[1]].append(row)
    assert len(trials) == 16 and len(verified) == (112 if confirmation else 217)
    print("case,reference_us,tui_lipan_us,paired_percent,standalone_us,fastest_peer,peer_us")
    for case, group in sorted(trials.items()):
        positions = (7, 2) if confirmation else (14, 1)
        times = {key: rotation(rows, *positions) for key, rows in group.items()}
        if confirmation:
            times.pop("interim-integrated")
            times.pop("interim-alone")
        reference = times.pop("reference")
        integrated = times.pop("tui-lipan")
        standalone = times.pop("lipan-render")
        if confirmation:
            assert set(times) == {"termbox2", "libvaxis"}
        else:
            assert len(times) == (10 if case.startswith(("wide", "syntax", "gradient")) else 11)
        best = min(times, key=lambda engine: median(times[engine]))
        print(
            f"{case},{median(reference):.4f},{median(integrated):.4f},"
            f"{change(integrated, reference):+.1f},{median(standalone):.4f},"
            f"{best},{median(times[best]):.4f}"
        )


def applications(prefix="", positions=(11, 1)):
    grouped = defaultdict(list)
    for row in read(prefix + "applications.csv"):
        grouped[row["mode"], row["app"]].append(row)
    assert len(grouped) == (8 if prefix else 22)
    print("mode,app,median_us,p95_us,cpu_us_per_key,bytes_per_key,pss_kib")
    times = {}
    for key, rows in sorted(grouped.items()):
        times[key] = rotation(rows, *positions)
        p95 = median(int(r["p95_ns"]) / 1000 for r in rows)
        cpu = median(int(r["total_cpu_ns"]) / int(r["keys"]) / 1000 for r in rows)
        size = median(int(r["total_bytes"]) / int(r["keys"]) for r in rows)
        memory = median(int(r["pss_kib"]) for r in rows)
        print(f"{key[0]},{key[1]},{median(times[key]):.3f},{p95:.3f},{cpu:.3f},{size:.2f},{memory:g}")
    print("mode,app,paired_percent")
    for mode in ("rapid", "paced"):
        for suffix in ("", "-live"):
            delta = change(times[mode, "tui-lipan" + suffix], times[mode, "reference" + suffix])
            print(f"{mode},tui-lipan{suffix},{delta:+.1f}")


if __name__ == "__main__":
    for final in (False, True):
        print("Confirmation" if final else "Initial comparison")
        grids("confirmation/" if final else "")
        if final:
            applications("confirmation/", (4, 2))
        else:
            applications()
    print("Extended application comparison")
    applications("extended/", (4, 3))
    print("0.1.1 grid comparison")
    grids("patch/")
