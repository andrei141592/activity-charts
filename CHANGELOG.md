# Changelog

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
