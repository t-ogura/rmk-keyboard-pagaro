#!/usr/bin/env python3
"""Where core 1 spent its time: the samples a `bench` build logs, by function.

    python3 tools/bench_pcs.py <elf of the same build> <log> [lines per part]

The log has lines `bench: pcs p.aaaaaaaa.n ...` (part of the frame, pc, how
often it was seen; 10 ms between samples, see src/bench.rs). The addresses
are looked up in the ELF's symbol table (`rust-nm`), so a function that was
inlined counts for the function it was inlined into.
"""
import bisect
import collections
import os
import re
import subprocess
import sys

PARTS = ["", "idle", "other", "timers", "render", "look", "update", "window", "read", "mix", "send", "open"]


def symbols(elf):
    nm = os.path.expanduser("~/.cargo/bin/rust-nm")
    out = subprocess.run([nm, "--numeric-sort", "--print-size", "--demangle", elf],
                         capture_output=True, text=True, check=True).stdout
    table = []
    for line in out.splitlines():
        m = re.match(r"([0-9a-f]{8}) ([0-9a-f]{8}) (\w) (.*)", line)
        if m and m.group(3) in "tTwW":
            table.append((int(m.group(1), 16) & ~1, int(m.group(2), 16), m.group(4)))
    table.sort()
    return table


def lookup(table, starts, pc):
    i = bisect.bisect_right(starts, pc) - 1
    if i >= 0:
        start, size, name = table[i]
        if pc < start + max(size, 2):
            return name
    return "? %08x" % pc


def short(name):
    name = re.sub(r"::h[0-9a-f]{16}$", "", name)
    return name if len(name) <= 110 else name[:50] + " ... " + name[-55:]


def main():
    elf, log = sys.argv[1], sys.argv[2]
    top = int(sys.argv[3]) if len(sys.argv) > 3 else 12
    table = symbols(elf)
    starts = [s[0] for s in table]
    by_part = collections.defaultdict(collections.Counter)
    for line in open(log, encoding="utf-8", errors="replace"):
        if "bench: pcs" not in line:
            continue
        for part, pc, n in re.findall(r" ([0-9a-f])\.([0-9a-f]{8})\.(\d+)", line):
            by_part[int(part, 16)][lookup(table, starts, int(pc, 16))] += int(n)
    total = sum(sum(c.values()) for c in by_part.values())
    if not total:
        sys.exit("no samples in " + log)
    print("%d samples (10 ms apart)" % total)
    for part in sorted(by_part):
        counts = by_part[part]
        n = sum(counts.values())
        name = "CORE 0" if part == 15 else PARTS[part] if part < len(PARTS) else str(part)
        print("\n%-7s %5d samples  %5.1f %%" % (name, n, 100.0 * n / total))
        for symbol, count in counts.most_common(top):
            print("    %5d  %5.1f %%  %s" % (count, 100.0 * count / total, short(symbol)))


main()
