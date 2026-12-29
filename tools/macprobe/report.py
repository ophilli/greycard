"""The samples as one Markdown table, a row a phase."""
import csv, sys

rows = [r for r in csv.DictReader(open(sys.argv[1])) if r["phase"] and r["idle"]]
num = lambda rs, k: [float(r[k] or 0) for r in rs]
mean = lambda x: sum(x) / len(x)
print("| Phase | Minutes | User % | System % | Idle % | Samples over 25% idle | Least free MB "
      "| Peak compressor MB | Peak swap MB | Decompressions/s | Swap in/out MB/s | Largest rustc |")
print("|" + "---|" * 12)
for p in dict.fromkeys(r["phase"] for r in rows):
    rs = [r for r in rows if r["phase"] == p]
    t, idle = num(rs, "time"), num(rs, "idle")
    big = max(rs, key=lambda r: float(r["biggest_mb"]))
    print(f"| {p} | {(t[-1] - t[0]) / 60:.1f} | {mean(num(rs, 'user')):.0f} | {mean(num(rs, 'sys')):.0f} "
          f"| {mean(idle):.0f} | {100 * sum(i > 25 for i in idle) / len(idle):.0f}% "
          f"| {min(num(rs, 'free_mb')):.0f} | {max(num(rs, 'compressor_mb')):.0f} "
          f"| {max(num(rs, 'swap_mb')):.0f} | {mean(num(rs, 'decompress_s')):.0f} "
          f"| {mean(num(rs, 'swapin_mb_s')):.1f} / {mean(num(rs, 'swapout_mb_s')):.1f} "
          f"| {big['biggest']} {float(big['biggest_mb']):.0f} MB |")
print("\nLittle idle and little swapping: the CPU is the limit. Much idle or system time "
      "with swapping and decompressions: memory is.")
