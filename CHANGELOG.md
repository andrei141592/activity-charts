# Changelog

## 1.0.0-rc.4 (2026-12-31)

- Check every five seconds for a higher-priority active GPU in automatic mode. Switch once readings are available and keep earlier samples. Explicit GPU selections and `off` stay unchanged.
- Track Btrfs filesystem and subvolume identity across device renumbering. Support one-time migration of verified legacy receipts during installation.
- Show Claude five-hour and weekly usage separately with independent reset times. Existing weekly caches still work. Subscription meters remain opt-in.

## 1.0.0-rc.3 (2026-12-28)

- Keep CPU, GPU and RAM bars on a fixed 0–100% scale across zoom levels and resets.
- Use session minima and maxima for automatic power, CPU and GPU temperatures, and VRAM. Restart to clear these bounds. Keep manual power ceilings and disk and network scaling unchanged.
- Bound process scans, socket dumps, descriptor lookups and ranking history. Pause the affected sampler for 10 seconds on overload and mark incomplete totals.
- Require Linux SOCK_DIAG for TCP process rankings. The external ss fallback could bypass the sampling limits.

## 1.0.0-rc.2 (2026-12-22)

- Port the dashboard, JSON CLI, installer and optional RAPL reader to Rust. Preserve existing TOML settings, v1 responses and user installation receipts.
- Overlay temperature and memory traces on adaptive charts with transparent SIXEL dots on supported terminals.
- Show energy and per-process totals for the visible interval. Keep controls visible and briefly show the selected interval while zooming.
- Show RAM bars and VRAM dots on independent axes. Hover left for RAM and right for VRAM rankings where supported.
- Group dashboard processes by name and reserve estimated background power before ranking apps.
- Read TCP counters through Linux SOCK_DIAG and GPU process usage through NVML where available.


## 1.0.0rc1

First public release candidate for Linux. Requires Python 3.11 or later.

- Live charts, stable time windows, reset and width-aware process rankings.
- Omarchy theme updates, a dedicated launcher and optional shortcut.
- Hardware discovery, optional RAPL service and on-demand process sampling.
- JSON CLI v1, agent skill and configuration validation.
- Memory detail line with a fixed reference and optional weekly Codex, Claude and Antigravity meters.
- User install, Python and Arch packaging, isolated tests and performance tooling.

### Known limitations

- History lasts up to one hour in memory and clears on exit. Hover rankings always reflect current activity.
- AC power is a component subtotal. Process watts are estimates. Network rankings cover visible established TCP connections.
- AMD and Intel GPU paths, Claude and Antigravity were tested with simulated inputs. Hardware and provider availability vary.
