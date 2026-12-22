# Activity Charts

A Linux terminal monitor for Omarchy and other desktops. Compare CPU, GPU, power, memory, disk and network history on a shared timeline. Hover over any chart to see which processes are busiest right now.

[Installation](#install) · [Hardware support](docs/compatibility.md) · [Agent API](docs/agent-api.md) · [Performance](docs/performance.md) · [MIT license](LICENSE)

![Activity Charts on Tokyo Night](preview.png)

[Watch the short demo](docs/screenshots/demo.gif) · [Gruvbox](docs/screenshots/gruvbox.png) · [Catppuccin Latte](docs/screenshots/catppuccin-latte.png)

The previews replay real sensor samples in an isolated Foot terminal. Process names and subscription usage are examples. The animation plays at three times normal speed.

## Omarchy bar widget

Install the plugin from the [Omarchy marketplace](https://plugins.omarchy.org/) or use the following command.

```sh
omarchy plugin add https://github.com/andrei141592/activity-charts.git --enable
```

**Left-click** the chart icon to open or focus the dashboard. **Right-click** to sample CPU, GPU, power, memory, disk and network once. Refresh takes a new sample. A dash means a reading is unavailable. The bar does no periodic sampling. The terminal dashboard samples while it is running.

The widget runs the bundled application with Python 3.11+, GNU timeout and Omarchy's Quickshell bar and terminal launcher. No separate installation, credential or privileged service is required. The dashboard shares the settings of any existing Activity Charts installation. Optional integrations stay opt-in.

Agents can run the included CLI directly without opening a terminal window.

```sh
~/.config/omarchy/plugins/io.github.andrei141592.activity-charts/activity-charts doctor --json
```

### Remove the widget

```sh
omarchy plugin remove io.github.andrei141592.activity-charts
```

This removes the widget checkout. A separate standalone installation and personal settings remain.

## Install

Use this alternative for a standalone terminal command or desktop launcher.

Use Linux, Python 3.11 or newer, and a UTF-8 terminal with true color, Braille and block glyphs. No third-party Python packages are needed at runtime. For the Omarchy launcher and optional agent skill, run

```sh
git clone https://github.com/andrei141592/activity-charts.git
cd activity-charts
./install --omarchy --skill
activity-charts doctor
activity-charts
```

The installer builds one executable in `~/.local/bin`. Keep that directory on PATH. It preserves existing configuration. Use `./install` alone for just the terminal dashboard. The optional switches register a desktop launcher and a skill under `~/.agents/skills/activity-charts`. The privileged power reader is separate and opt-in.

`./install --remove` preserves settings and removes only unchanged files recorded by this installer in `${XDG_CONFIG_HOME:-~/.config}/activity-charts/.install-v1.json`. Use the same HOME and XDG directories for upgrades and removal. The installer refuses to overwrite untracked or changed launchers, desktop entries and icons, and does not follow symlinks at those destinations or in their parent directories. For older installs without a receipt, inspect and move any conflicting files aside before reinstalling.

On Arch, use `tools/arch-package` to build a local package in dist. Review the package, then use `sudo pacman -U dist/activity-charts-*.pkg.tar.zst` with a single matching file. Remove with `sudo pacman -R activity-charts`. Avoid mixing package and user installs. A Python wheel can also be built with `python -m build --wheel` from a development environment with build installed.

## Omarchy

The launcher uses Omarchy's default terminal and focuses an existing Activity Charts window. The application ID is `org.omarchy.activity-charts`. To opt into Super + Shift + T, merge [the binding](integrations/omarchy/bindings.lua) into `~/.config/hypr/bindings.lua`. An optional [floating rule](integrations/omarchy/window.lua) goes in `~/.config/hypr/hyprland.lua`. Remove those snippets manually when uninstalling. The launcher leaves the standard Activity binding untouched by default.

The dashboard follows Omarchy palette changes live. Set `ACTIVITY_CONFIG` to use a TOML file in another location. See [settings and troubleshooting](docs/configuration.md). Use `-` for a longer time range, `+` for a shorter range, `r` to reset and `q` to quit. The minimum size is 44 columns by 16 rows.

## For agents

```sh
activity-charts status --json
activity-charts top cpu --json --limit 5
activity-charts sensors --json
activity-charts config validate --json
```

See the [CLI reference](docs/agent-api.md), [JSON schema](docs/response.schema.json) and [agent skill](skills/activity-charts/SKILL.md).

Example request for a coding agent

> Install Activity Charts from this checkout for my user, enable the Omarchy launcher and agent skill, and check doctor and status in JSON mode. Preserve my shortcuts and existing settings. Leave optional subscriptions and privileged services disabled.

## Subscription meters

Edit `enabled` under `[subscriptions]` in the TOML file, then restart Activity. Order determines placement. Use `[]` to disable all meters or `["codex", "claude"]` for two. A dash means no valid reading is available. If space is tight, meters shrink to percentages, then initials, then disappear. They never take a chart row.

- **Codex** reads recent local token-count events under `$CODEX_HOME/sessions` (default `~/.codex/sessions`). It uses the latest weekly percentage it finds until that window resets. The default refresh interval is 15 seconds. Usage on other devices may be missing until the next local update.
- **Claude** reads a small local cache populated by the [Claude Code status line](https://code.claude.com/docs/en/statusline). Add the following property to your Claude Code settings, merging with existing settings. If you already have a status line, pipe a copy of its original JSON input through the command and discard its stdout to keep your current display. Run Claude Code on a subscription that supplies weekly rate limits.

```json
{
  "statusLine": {
    "type": "command",
    "command": "$HOME/.local/bin/activity-charts --claude-status"
  }
}
```

The helper stores only the weekly percentage and reset timestamp in `$XDG_CACHE_HOME/activity-charts/claude.json` (default cache root `~/.cache`). It also prints a short status line for Claude Code.

- **Antigravity** is opt-in. Install and sign in to [Antigravity CLI](https://antigravity.google/docs/cli/commands/usage/), then run `agy usage --json` to check your model group name. Set `group` under `[subscriptions.antigravity]` and add `"antigravity"` to the enabled list. The dashboard runs this command in the background every five minutes by default. This can contact Google. The reader expects a weekly bucket with a remaining fraction under `command.data.groups[].buckets[]`. It displays the selected group's usage, not a sum across groups.

Keep credentials, session logs and caches outside the repository. No API keys belong in the TOML file.

## Hardware support

CPU and memory use Linux procfs. The monitor discovers physical disks, network interfaces, batteries and hwmon sensors. NVIDIA uses the driver library through ctypes, with nvidia-smi as a fallback. AMD and Intel support depends on what the kernel exposes through sysfs. Intel systems lacking a busy counter may show no GPU utilization. Select devices explicitly under `[hardware]` when needed. See [performance measurements](docs/performance.md).

For CPU watts, see the [optional package power reader](integrations/systemd/README.md). On AC, CPU and GPU readings form a subtotal. Battery discharge can provide whole-system draw. The dashboard never requires root.

## Tests

Run `python3 -B -m unittest -v` from the repository root. Tests use synthetic provider data and require no subscriptions.

## Reading the history

By default, `default_minutes = "live"` plots one new reading per column, normally once per second. The live view sits between the shorter and longer timed views according to terminal width.

In timed views, the selected time window starts at full width, with empty space for time before startup. Each column covers a fixed interval. At 150 plot columns and 15 minutes, each column averages six seconds of readings. The rightmost interval is live. Completed intervals scroll left without changing. Changing zoom or terminal width deliberately regroups the raw samples. Restarting clears the in-memory history.

The `[scales]` table sets fixed chart ceilings. Power uses a linear watt scale. Disk and network bars use a logarithmic scale, with height proportional to `log(1 + rate in kB/s)`. Values above the ceiling fill the chart while live labels show the measured rate. The dotted memory line tracks changes from the first reading after launch or reset. It moves one, two or three steps up or down at 0.1, 0.4 and 1.5 GB (or GiB), then stays at the edge. Press `r` to recenter it and clear history. Green bars still show absolute usage. Temperature dots use a fixed 20–100 °C scale. Their arrow labels report the lowest and highest visible readings.

## Reset and live process rankings

Press `r` or `R` to discard chart history and start a fresh measurement interval. Zoom and subscription readings are preserved. Chart history stays in memory for up to 3,601 samples.

In a terminal that supports SGR mouse motion, point anywhere in a chart panel. The footer shows the latest sample time and as many current contributors as fit on one line, largest first, with process names and PIDs. The ranking refreshes every second even with a stationary pointer. Every part of a panel shows the same ranking at every zoom level. Move onto the footer to restore the usual controls. Process rankings are not stored in chart history. Only processes visible to the current user can be included. Very short jobs and connections can fall between samples.

- CPU shows a share of total CPU capacity. Memory ranks resident bytes (RSS), which may include shared pages.
- GPU shows NVIDIA streaming multiprocessor utilization from `nvidia-smi pmon` for GPU 0 when available.
- Power estimates allocate the measured CPU package and GPU watts separately in proportion to visible CPU and GPU activity. These include idle power, omit unassigned components and are not direct process measurements.
- Disk uses Linux per-process storage I/O counters across devices. It ranks combined reads and writes.
- Network uses changes in non-loopback established TCP socket counters from `ss` (iproute2). It ranks combined downloads and uploads. UDP and sockets without a visible owner are excluded.

The rankings can therefore differ from system-wide totals. The monitor requires no additional privileges.

## License

[MIT](LICENSE)
