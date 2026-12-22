---
name: activity-charts
description: Inspect Linux resource usage, identify busy processes, check hardware coverage, or validate Activity Charts settings through its JSON CLI. Use for live system diagnostics on hosts with Activity Charts, not for retrieving historical process data.
---

Run `activity-charts doctor --json` first when capabilities are unknown. Check `data.warnings` and use `activity-charts sensors --json` to see selected devices and alternatives. A missing sensor is represented by null.

Use `activity-charts status --json --interval 1` for current measurements. For the busiest processes, run `activity-charts top cpu --limit 5 --json`. Replace cpu with gpu, power, memory, disk or network. A longer interval smooths short CPU and transfer bursts. Do not start the dashboard to answer a metrics question.

Read the unit and availability fields. Power rankings estimate active usage, reserving background draw. The dashboard learns a low-load reference. A one-shot CLI sample weights current watts by utilization. A CPU and GPU sum excludes other hardware. Network rankings are TCP only. Memory RSS can count shared pages more than once. Keep process names and usage reports local unless the user requests sharing them.

The default settings file is `$XDG_CONFIG_HOME/activity-charts/activity.toml`, with XDG_CONFIG_HOME defaulting to `~/.config`. Check ACTIVITY_CONFIG for an override. Follow existing symlinks. Use `activity-charts config show --json` to inspect effective values and `activity-charts config validate --json` after edits. Preserve unrelated settings. Subscription meters are opt-in. The power reader is a separate system service.
