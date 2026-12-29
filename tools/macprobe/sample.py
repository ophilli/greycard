"""Every few seconds, one CSV row: where a Mac's CPU time and memory go."""
import csv, os, re, subprocess, sys, time

out, phase_file = sys.argv[1], sys.argv[2]
run = lambda *a: subprocess.run(a, capture_output=True, text=True).stdout
UNIT = {"B": 1 / 1048576, "K": 1 / 1024, "M": 1, "G": 1024}


def mb(s):
    m = re.match(r"([\d.]+)([BKMG])", s)
    return float(m[1]) * UNIT[m[2]] if m else 0.0


def vm():
    t = run("vm_stat")
    page = int(re.search(r"page size of (\d+)", t)[1])
    v = {k.strip('" '): int(n) for k, n in re.findall(r"^(.+?):\s+(\d+)\.", t, re.M)}
    return page, v


COLS = ("time phase user sys idle load free_mb compressor_mb swap_mb decompress_s "
        "compress_s swapin_mb_s swapout_mb_s pagein_mb_s rustcs biggest_mb biggest").split()
with open(out, "w", newline="") as f:
    w = csv.writer(f)
    w.writerow(COLS)
    page, a = vm()
    ta = time.time()
    while True:
        # top's second sample is the interval's; its MEM counts compressed
        # pages, which a process's resident size leaves out.
        top = run("top", "-l", "2", "-s", "4", "-n", "12", "-o", "mem",
                  "-stats", "pid,mem,command").rsplit("Processes:", 1)[-1]
        cpu = re.search(r"([\d.]+)% user, ([\d.]+)% sys, ([\d.]+)% idle", top)
        load = re.search(r"Load Avg: ([\d.]+)", top)
        _, b = vm()
        tb = time.time()
        rate = lambda k: (b.get(k, 0) - a.get(k, 0)) / (tb - ta)
        swap = re.search(r"used = ([\d.]+)M", run("sysctl", "-n", "vm.swapusage"))
        crates = dict(re.findall(r"^\s*(\d+) \S*rustc .*?--crate-name (\S+)",
                                 run("ps", "-axww", "-o", "pid=,command="), re.M))
        big = [(mb(m), crates[p]) for p, m in
               re.findall(r"^(\d+)\S*\s+([\d.]+[BKMG])", top, re.M) if p in crates]
        size, name = max(big, default=(0, ""))
        phase = open(phase_file).read().strip() if os.path.exists(phase_file) else ""
        m = page / 1048576
        w.writerow([round(tb), phase, *(cpu.groups() if cpu else ("", "", "")),
                    load[1] if load else "",
                    round((b["Pages free"] + b["Pages speculative"]) * m),
                    round(b["Pages occupied by compressor"] * m), swap[1] if swap else "",
                    round(rate("Decompressions")), round(rate("Compressions")),
                    round(rate("Swapins") * m, 1), round(rate("Swapouts") * m, 1),
                    round(rate("Pageins") * m, 1), len(crates), round(size), name])
        f.flush()
        a, ta = b, tb
