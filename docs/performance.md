# Performance measurements

## Sampling limits after RC2 · 2026-12-23

The regression tests in `src/process.rs` and `src/tcp.rs` exercise an oversized process directory (4,096 numeric entries), 8,292 descriptor links, 513 process directories, a shared IPv4/IPv6 message budget, deadline expiry, cooldown and counter recovery. A churn test supplies 1,024 new process identities per second for 180 simulated seconds. It checks that older blocks expire while recent interval totals remain accurate. Run `cargo test --locked` to repeat these checks.

Two additional local runs used a private Linux network namespace with 650 IPv4 and 650 IPv6 loopback pairs. The 2,600 established endpoints exceeded the record budget even though loopback traffic is filtered. The TCP ranking became unavailable while the memory query succeeded. After closing those sockets and generating traffic on a private non-loopback address, TCP hover resumed without restarting. Both 14-second runs produced 15 dashboard updates and marked the incomplete interval.

On the same i7-13620H laptop and RTX 5060, one 12-second SIXEL run per case (170 × 40, two-minute interval, AC) measured 0.90% CPU before and 0.89% after without hover. RAM hover measured 0.85% before and 0.95% after. Peak RSS ranged from 31.94 to 32.19 MiB. These short desktop measurements include startup and are sensitive to background load. The change limits worst-case work on busy hosts.


## Rust RC2 compared with published Python RC1 · 2026-12-22

The source of GitHub main at `7364cf3` matched the RC1 tag. On an Intel Core i7-13620H laptop with RTX 5060 graphics, NVMe, Ethernet and Wi-Fi, both builds used a two-minute window, the Codex meter and a 170 × 41 private terminal. Python used fixed limits and Rust used dynamic scales with SIXEL. CPU includes completed helpers. 100% is one logical CPU. Terminal rendering, compositor and power service costs are excluded.

After three seconds of warmup, each build ran for 32 seconds without hover and 32 seconds with RAM hover. This includes Rust history compression. Rust then ran for 16 seconds with VRAM hover.

| Scenario | Python CPU | Rust CPU | Python peak RSS | Rust peak RSS |
|---|---:|---:|---:|---:|
| Normal | 0.25% | 0.69% | 45.44 MiB | 33.00 MiB |
| RAM hover | 0.88% | 0.75% | 45.69 MiB | 33.19 MiB |
| VRAM hover | unavailable | 0.63% | unavailable | 33.19 MiB |

Rust continuously samples process history, increasing background CPU. Python sampled processes on hover. In three additional paired 16-second runs per scenario including startup, median CPU was 0.82% versus 0.85% without hover and 1.40% versus 0.94% with RAM hover, Python first. Median time to first frame without hover fell from 285 to 236 ms. Rust sent 52% more terminal data without hover and 36% more with RAM hover. Background load varied. These short runs do not establish memory use after an hour.

## Rust dashboard compared with optimized Python · 2026-12-22

Three paired 16-second runs per scenario on the test laptop used the same live settings, Codex meter, 170 × 41 SIXEL terminal and hardware as below. The order was reversed in the second round. The test verified that the renderer produced SIXEL data and that the Memory ranking appeared on hover. CPU includes completed child processes, with 100% equal to one logical CPU. The terminal, compositor and power service are excluded.

| Scenario | Median CPU | Median peak RSS | Median first frame |
|---|---:|---:|---:|
| Optimized Python, no hover | 1.57% | 47.08 MiB | 284 ms |
| Rust, no hover | 0.78% | 32.26 MiB | 234 ms |
| Optimized Python, Memory hover | 1.62% | 47.11 MiB | 292 ms |
| Rust, Memory hover | 0.82% | 32.27 MiB | 234 ms |

Rust CPU readings were 0.78, 0.83 and 0.75% without hover, then 0.80, 0.83 and 0.82% with hover. Python readings were 1.56, 1.60 and 1.57%, then 1.62, 1.76 and 1.62%. The Rust dashboard sends chart and ranking changes in one synchronized update per sample. Python often sent a second update for rankings. The earlier prototypes timed only process scanning and missed the savings elsewhere.

These runs include startup and stop before the first 30-sample compression block. They measure a working desktop under variable load. The Rust renderer also matched all bytes of 72 synthetic Python reference frames across four sizes, three zoom levels, three history lengths and two rendering modes.

Two additional 36-second runs included the first compression block. At 170 × 40 with SIXEL, the Rust dashboard measured 0.74% CPU without hover and 0.80% with Memory hover. Both peaked at 32.96 MiB RSS.

## Historical Python measurements

## Optimized Python candidate on the test laptop · 2026-12-22

Three paired 16-second runs per scenario compared the feature build (`ad5891b20cc7`) with the optimized zipapp (`472a444ad34f`). Both used the same live settings, Codex meter and 170 × 41 SIXEL terminal described below. The order reversed in round two. CPU includes child processes and excludes the terminal. 100% represents one logical CPU.

| Scenario | Before, median CPU | After, median CPU | Reduction | Peak RSS before → after |
|---|---:|---:|---:|---:|
| No hover | 5.97% | 1.60% | 73% | 46.62 → 47.02 MiB |
| Memory hover | 6.06% | 1.68% | 72% | 46.62 → 47.02 MiB |

No-hover readings were 5.97, 6.36, 5.51% before and 1.54, 1.60, 2.36% after. Hover readings were 6.06, 5.96, 10.74% before and 1.57, 1.68, 2.70% after. Desktop load increased during round three, which also overlapped other tests. The earlier release still used less CPU in the separate comparison below. It lacked continuous interval rankings and the new rendering features.

- A separate 40-second observation of the installed dashboard after startup measured 1.02% CPU including zero recorded CPU time for completed children. This excludes Foot.
- Completed helper processes fell from a median 4.30% and 4.43% CPU to zero in both scenarios. Empty NVML samples keep the driver connection active. Linux SOCK_DIAG supplies TCP counters directly, with cached ownership checks. Unsupported systems may still incur helper costs.
- The one-hour simulation described below used 1.65 MiB of additional private memory, reaching 1.68 MiB after all rankings, down from 54.68 and 56.75 MiB. The simulation repeats values that compress well. Real usage depends on process churn and activity. Thirty-sample blocks keep totals and compressed samples for exact partial windows.
- Output matched byte for byte across 72 synthetic chart cases covering four terminal sizes, three intervals, three history lengths and two rendering modes.
- A temporary C++17 prototype compiled with `-O3` measured only the process counter scan. Across three sets of 80 scans with 182–194 processes, median CPU time per scan was 8.85 ms in the feature build, 4.86 ms in optimized Python and 3.47 ms in C++. At one scan per second the remaining difference is about 0.14 percentage points of one CPU. A full native rewrite was not benchmarked.
- `tools/bench.py` now subtracts inherited child CPU time. A shell that used exec after other commands could inflate earlier measurements. This was reproduced independently. The cause of individual historical spikes remains uncertain.

## Original comparison before optimization · 2026-12-22

The baseline is GitHub main at `7364cf3`. Its monitoring source matches tag `v1.0.0rc1`. The candidate is the uncommitted build with dynamic axes, SIXEL overlays, continuous process history, two hover rankings and the three-second interval preview. Its installed zipapp SHA-256 starts with `ad5891b20cc7`.

### Method

- Intel Core i7-13620H, 16 logical CPUs, RTX 5060 Laptop GPU, NVMe, Ethernet and Wi-Fi, AC power, Python 3.14.10. The normal desktop and its running dashboard remained in place.
- Three sequential 16-second runs per build per scenario, reversing build order in round two. Each started with empty history in a private 170 × 41 terminal with 11 × 25 pixel cells. Memory hover began after the first frame and was verified from the output.
- Both used live mode, the same panel order, hardware selection and Codex meter. Old limits were 150 W, 7000 MB/s disk and 1250 MB/s network. The candidate used automatic limits and received a SIXEL capability response. Both configurations passed validation.
- CPU is user plus system time for the program and completed children divided by elapsed time. 100% is one logical CPU. Peak resident memory was sampled every 250 ms for the dashboard alone. Output was drained without rendering. These tests exclude the terminal emulator, desktop compositor and power service. Traffic and system load varied.

### Medians

| Build | Pointer | CPU (% of one logical CPU) | Peak RSS (MiB) | Private at end (MiB) | Output (kB) | First frame (ms) |
|---|---|---:|---:|---:|---:|---:|
| Baseline | No hover | 0.72 | 45.41 | 32.86 | 195.4 | 275 |
| Candidate | No hover | 5.96 | 46.59 | 33.86 | 342.7 | 284 |
| Baseline | Memory hover | 1.16 | 45.55 | 33.11 | 204.3 | 279 |
| Candidate | Memory hover | 4.8 | 46.66 | 33.9 | 349.9 | 284 |

CPU readings per run, in order (percent of one logical CPU)

- old idle 0.72, 0.74, 0.72
- new idle 3.9, 6.0, 5.96
- old hover 1.16, 1.17, 1.11
- new hover 5.65, 3.04, 4.8

### Interpretation

Without hover the median increase was 5.24 percentage points of one logical CPU, equivalent to about 0.33 percentage points of the 16-thread machine's nominal CPU capacity. During memory hover the increase was 3.64 points of one logical CPU. These short runs do not establish that hovering reduces load. The candidate's costs vary with GPU sampling. The earlier 70–91% CPU readings from five-second tests did not recur here. Their cause remains unknown.

The candidate sent about 75% more terminal data without hover and 71% more on hover. Its first frame arrived within 10 ms of the baseline median in both cases. The new hover layout can write a second update between chart samples. The sensor sampling target remains one per second.

A separate 159-second observation of the running candidate on the laptop display measured about 1.02% for the dashboard, 4.35% for completed children and 0.29% for Foot, each as a fraction of one logical CPU. The resident dashboard's private dirty memory grew by 2.27 MiB over that interval. Live child processes included both `ss` and `nvidia-smi`.

In a separate 90-query driver probe, the NVML size query returned a buffer size on every call. The data query returned "not found" 22 times and succeeded 68 times. In `Nvidia.process_loads` that status on the second call raises an exception. `ProcessSampler.measure` then disables the direct driver connection for that sampler and falls back to launching `nvidia-smi pmon` for subsequent readings. An empty sample can therefore increase load until reset or restart.

### Separate diagnostics

- A 20-second instrumented run stayed on NVML and used 3.07% CPU. Average CPU per call was 1.50 ms for NVML GPU process readings, 4.37 ms for the process counter scan and 15.36 ms for the TCP helper `ss`. Eight separate `nvidia-smi pmon` invocations averaged 28.89 ms of child CPU each.
- With process collection bypassed in a temporary test wrapper, a 12-second no-hover run used 0.95% CPU. This isolates a major cost but removes the data needed for interval rankings.
- Synthetic replay with a full plot, 67 timed frames per case after warmup, measured median CPU time to build a live frame at 1.51 ms for the baseline, 2.20 ms for candidate text mode and 3.52 ms for candidate SIXEL. With the one-hour view these were 3.20, 5.08 and 7.68 ms. These timings exclude the terminal and sampling.
- A separate synthetic history simulation held 160 resident processes, 30 CPU and power contributors, two GPU contributors and four disk and four network contributors per second. The candidate added 54.68 MiB of private memory after 3,600 intervals and 56.75 MiB after caching all six rankings. This is an estimate for that workload, not a measured hour on the desktop. Process count and churn affect memory. The first one-hour memory ranking took 38.54 ms of CPU, then 1.49 ms with cached blocks.

## Earlier measurements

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
