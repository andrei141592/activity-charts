# Hardware and desktop support

Run `activity-charts doctor` and `activity-charts sensors` to check your machine. A missing reading appears as a dash. Use [device settings](configuration.md) to change automatic selections.

| Area | Support | Validation |
|---|---|---|
| Desktop | Linux, native Rust binary, UTF-8 terminal with true color and block and Braille glyphs. Minimum 44 × 16. Hover needs SGR mouse motion. | Omarchy with Foot and isolated terminal tests. Other desktops use a fallback palette. |
| CPU and memory | Linux procfs. Temperature requires a readable sensor. | Intel Core i7 laptop |
| NVIDIA | NVML with an nvidia-smi fallback. GPU process ranking uses NVML or nvidia-smi pmon. | RTX 5060 Laptop GPU |
| AMD and Intel graphics | One selected DRM card. Utilization, temperature and power depend on driver counters. | Simulated sysfs, including unavailable counters |
| Power | Optional [RAPL reader](../integrations/systemd/README.md) for CPU package watts. Battery discharge can show whole-system draw. AC totals cover measured components only. | Intel package readings and simulated battery data |
| Disk and network | Whole-device disk chart and physical network interfaces. Disk rankings span devices. TCP rankings require SOCK_DIAG and exclude UDP. [Sampling limits](../README.md#sampling-limits) apply to process rankings. | NVMe and Wi-Fi |
| Subscription meters | Disabled by default. Codex reads local session logs, Claude requires a status-line cache and Antigravity runs the signed-in agy CLI. | Live Codex, simulated Claude and Antigravity |

The dashboard needs no root privileges. Leave the optional power service disabled unless you need package readings. Per-process watts are estimates. Keep process names, paths and raw session logs out of public issue reports.
