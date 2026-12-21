# Performance measurements

These are short local measurements on an Intel Core i7-13620H with an NVIDIA RTX 5060 Laptop GPU on Omarchy, Python 3.14. Both versions ran in a private 170 × 40 pseudo-terminal for 20 seconds, starting with empty history and Codex enabled. CPU includes the dashboard and completed child commands. 100% means one logical CPU. Peak RSS covers the dashboard process only. The hover run held the pointer over memory.

| Metric | Original | Release candidate |
|---|---:|---:|
| CPU, no hover | 7.66% | 0.67% |
| CPU, memory hover | 7.31% | 1.19% |
| Terminal bytes, no hover | 2,784,969 | 254,804 |
| Peak RSS, no hover | 19.67 MiB | 46.97 MiB |

The driver handle trades memory for lower CPU and fewer process launches. Initializing NVML alone added about 22 MiB of private dirty memory in an isolated probe. The previous tool started external programs whose memory is excluded from peak RSS. Setting `hardware.gpu = "off"` avoids NVML entirely.

Run these from a checkout for a local comparison.

```sh
python3 tools/bench.py ./activity-charts --seconds 20
python3 tools/bench.py ./activity-charts --seconds 20 --hover
```

The benchmark drains output without rendering it. It excludes terminal emulator, desktop compositor and power service costs. Startup, machine load, sensor support, active subscriptions, terminal size and how much history has filled all affect the result. These numbers are not a performance guarantee.

On the test laptop (Intel Core i7-13620H, RTX 5060 Laptop GPU), the memory detail update measured 0.57% CPU idle and 1.85% with memory hover in separate 20-second, 170 × 40 runs. Peak RSS was 46.86 and 47.17 MiB respectively.

## Startup memory update

On the same hardware, standalone builds with Codex and NVIDIA monitoring enabled ran for 20 seconds each in private 170 × 40 terminals. Deferring CLI and optional imports and scanning the Codex log buffer in place reduced peak RSS from 47.05 to 45.46 MiB idle and 47.17 to 45.70 MiB during memory hover. Private memory at idle went from 33.73 to 32.89 MiB. CPU was 0.65% then 0.61% idle and 2.04% then 2.29% on hover. These single runs overlapped briefly and cannot establish a CPU trend. A six-second diagnostic with GPU disabled peaked at 18.41 MiB.
