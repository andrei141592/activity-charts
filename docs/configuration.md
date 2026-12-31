# Settings

Copy [activity.example.toml](../activity.example.toml) to `~/.config/activity-charts/activity.toml` or use `ACTIVITY_CONFIG`. The user installer preserves existing files and symlinks. Change only the options you need, validate with `activity-charts config validate`, then restart the dashboard. The Omarchy palette updates automatically without a restart.

| Field | Accepted values |
|---|---|
| order | List the six panel names once each, top to bottom |
| extra_rows | Priority for placing a gap after a panel when two positions are equally close. All plots stay the same height. |
| temperatures | Any of cpu, gpu, disk or network |
| default_minutes | 2 (default), 5, 15, 30 or 60. Legacy "live" and 0 settings select 2 minutes. |
| memory_unit | "GB" or "GiB" |
| hardware.gpu | "auto", "off" or DRM card name such as "card1" |
| hardware.disk | "auto", "off" or whole-device name such as "sda" |
| hardware.network | "auto", "off" or interface name such as "wlan0" |
| hardware.battery | "auto", "off" or power supply name such as "BAT0" |
| scales | For power_watts, disk_mb_s and network_mb_s, use 0 for automatic scaling (default) or an integer from 1 to 99999 for a fixed ceiling |
| subscriptions.enabled | Ordered list drawn from codex, claude and antigravity. Empty by default |
| subscriptions.bar_width | Maximum meter width in characters, 4–40 |
| subscriptions.refresh_seconds | Local polling period, 5–3600 seconds |
| subscriptions.antigravity | Exact group name and refresh_seconds from 60 to 86400 |

Run `activity-charts sensors` before selecting a specific device. Automatic disk selection prefers a non-removable NVMe device, then other non-removable devices. Network totals include physical interfaces. Automatic GPU selection skips suspended cards at startup and prefers NVIDIA, then AMD, then Intel. Every five seconds the dashboard checks for a higher-priority active GPU and switches when readings become available. Existing samples remain in the chart. Explicitly selecting a GPU can wake it. Use "off" on a laptop if keeping the discrete GPU asleep is more important than tracking it.

## Troubleshooting

- Missing values appear as dashes. Check `activity-charts doctor` first. Some drivers expose temperatures without a utilization counter.
- No CPU watts? See the [optional power reader](../integrations/systemd/README.md).
- No hover? The terminal must support SGR mouse motion. Some multiplexers intercept it. Try a standalone terminal.
- No subscription usage? Check the provider settings and the reset time. Unavailable data never counts as zero.
- On Omarchy, the palette comes from `$XDG_STATE_HOME/omarchy/current/theme/colors.toml`, normally under `~/.local/state`. Other desktops use a built-in dark palette.
