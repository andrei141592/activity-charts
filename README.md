# Activity Charts

Activity Charts is a Rust terminal monitor for Linux and Omarchy. Follow CPU, GPU, power, memory, disk and network activity on one timeline. Hover over a chart to see which apps are busy now and which used the most over the selected interval.

[Download RC4](https://github.com/andrei141592/activity-charts/releases/tag/v1.0.0-rc.4) · [Install](#install) · [Hardware support](docs/compatibility.md) · [Agent API](docs/agent-api.md) · [Performance](docs/performance.md)

![Activity Charts RC2 in Tokyo Night showing six charts, RAM bars, VRAM dots and two-minute energy rankings](preview.png)

**[Watch the 12-second demo](docs/screenshots/demo.gif)** · [Tokyo Night · energy](docs/screenshots/tokyo-night.png) · [Gruvbox · RAM](docs/screenshots/gruvbox.png) · [Catppuccin Latte · VRAM](docs/screenshots/catppuccin-latte.png)

- **Memory** overlays RAM bars and VRAM dots. Hover on the left for RAM rankings or the right for VRAM rankings.
- **Power** shows current watts in the header and accumulated watt-hours on the right. Move off the charts to see the top apps by estimated energy use.
- **Zoom** with `-` for a longer interval or `+` for a shorter one, from two minutes to one hour. Press `r` to reset or `q` to quit.

<details>
<summary>See the live and interval rankings in two more themes</summary>

**Gruvbox · RAM hover**

![Gruvbox dashboard with live RAM in MiB and two-minute totals in MiB-minutes](docs/screenshots/gruvbox.png)

**Catppuccin Latte · VRAM hover**

![Catppuccin Latte dashboard with live and cumulative VRAM rankings](docs/screenshots/catppuccin-latte.png)

</details>

The previews use the RC2 renderer in Foot with recorded sensor history. VRAM readings, process rankings and optional subscription meters use example data. The demo plays at three times normal speed.

RC4 detects higher-priority GPUs as they wake up, supports Btrfs device renumbering and adds a five-hour Claude meter. RC3 fixes CPU, GPU and RAM scales at 0–100% and adds [sampling limits](#sampling-limits). The previews above show the earlier adaptive percentage axes.

## Omarchy bar widget

The command below installs from GitHub. Marketplace review is pending.

```sh
omarchy plugin add https://github.com/andrei141592/activity-charts.git --enable
```

**Left-click** the chart icon to open or focus the dashboard. **Right-click** to sample CPU, GPU, power, memory, disk and network once. Refresh takes a new sample. A dash means a reading is unavailable. The bar does no periodic sampling. The terminal dashboard samples while it is running.

The widget uses Omarchy's Quickshell bar, terminal launcher and GNU timeout. The source checkout builds a native executable on first use. Install stable Rust, Cargo and a C linker before opening it. The first build needs access to the locked crates or a populated Cargo cache. Later launches reuse the local binary. The dashboard shares the settings of any existing Activity Charts installation. Optional integrations stay opt-in.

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

### Standalone executable

On Linux x86-64 with glibc 2.39 or newer, download `activity-charts` and `SHA256SUMS` from [the RC4 release](https://github.com/andrei141592/activity-charts/releases/tag/v1.0.0-rc.4) into an empty directory. Verify the checksum before running the dashboard.

```sh
sha256sum --check SHA256SUMS
chmod +x activity-charts
./activity-charts doctor
./activity-charts
```

### Build from source

Use Linux and a UTF-8 terminal with true color, Braille and block glyphs. Build from source with stable Rust, Cargo and a C linker (on Arch, install `rust` and `base-devel`). Run `tools/build` for the native binaries in `dist/`. The installed monitor needs neither a compiler nor a Python interpreter. For the Omarchy launcher and optional agent skill, run

```sh
git clone https://github.com/andrei141592/activity-charts.git
cd activity-charts
./install --omarchy --skill
activity-charts doctor
activity-charts
```

The installer builds one executable in `~/.local/bin`. Keep that directory on PATH. It preserves existing configuration. Use `./install` alone for just the terminal dashboard. The optional switches register a desktop launcher and a skill under `~/.agents/skills/activity-charts`. The privileged power reader is separate and opt-in.

`./install --remove` preserves settings and removes only unchanged files recorded by this installer in `${XDG_CONFIG_HOME:-~/.config}/activity-charts/.install-v1.json`. Use the same HOME and XDG directories for upgrades and removal. The installer refuses to overwrite untracked or changed launchers, desktop entries and icons, and does not follow symlinks at those destinations or in their parent directories. For older installs without a receipt, inspect and move any conflicting files aside before reinstalling.

On Btrfs, new receipts also record the filesystem and subvolume identity from `statfs` so device renumbering across boots does not block upgrades. For a legacy four-field record, check the original path, owner, inode, nanosecond ctime and SHA-256 against the existing installation. Only after confirming that the anonymous device number alone changed, run `./install --previous-btrfs-device OLD_NUMBER` with the first number from that record and the original installation options. This one-time option cannot be used with `--remove` and never overrides a recorded filesystem ID.

On Arch, use `tools/arch-package` to build a local package in dist. Review the package, then use `sudo pacman -U dist/activity-charts-*.pkg.tar.zst` with a single matching file. Remove with `sudo pacman -R activity-charts`. Avoid mixing package and user installs.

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

Edit `enabled` under `[subscriptions]` in the TOML file, then restart Activity Charts. Order determines placement. Use `[]` to disable all meters or `["codex", "claude"]` for two. A dash means no valid reading is available. If space is tight, meters shrink to percentages, then initials, then disappear. They never take a chart row.

- **Codex** reads recent local token-count events under `$CODEX_HOME/sessions` (default `~/.codex/sessions`). It uses the latest weekly percentage it finds until that window resets. The default refresh interval is 15 seconds. Usage on other devices may be missing until the next local update.
- **Claude** reads a small local cache populated by the [Claude Code status line](https://code.claude.com/docs/en/statusline). Add the following property to your Claude Code settings, merging with existing settings. If you already have a status line, pipe a copy of its original JSON input through the command and discard its stdout to keep your current display. Run Claude Code on a subscription that supplies rate limits.

```json
{
  "statusLine": {
    "type": "command",
    "command": "$HOME/.local/bin/activity-charts --claude-status"
  }
}
```

The helper stores only the weekly and five-hour session percentages and their independent reset timestamps in `$XDG_CACHE_HOME/activity-charts/claude.json` (default cache root `~/.cache`). It also prints a short status line for Claude Code.

- **Antigravity** is opt-in. Install and sign in to [Antigravity CLI](https://antigravity.google/docs/cli/commands/usage/), then run `agy usage --json` to check your model group name. Set `group` under `[subscriptions.antigravity]` and add `"antigravity"` to the enabled list. The dashboard runs this command in the background every five minutes by default. This can contact Google. The reader expects a weekly bucket with a remaining fraction under `command.data.groups[].buckets[]`. It displays the selected group's usage, not a sum across groups.

Keep credentials, session logs and caches outside the repository. No API keys belong in the TOML file.

## Hardware support

CPU and memory use Linux procfs. The monitor discovers physical disks, network interfaces, batteries and hwmon sensors. NVIDIA uses NVML, with nvidia-smi as a fallback. AMD and Intel support depends on what the kernel exposes through sysfs. Intel systems lacking a busy counter may show no GPU utilization. Select devices explicitly under `[hardware]` when needed. See [performance measurements](docs/performance.md).

For CPU watts, see the [optional package power reader](integrations/systemd/README.md). On AC, CPU and GPU readings form a subtotal. Battery discharge can provide whole-system draw. The dashboard never requires root.

## Tests

Run `cargo test --locked`, then `tools/build` and `python3 -B -m unittest -v` from the repository root. Tests use synthetic provider data and require no subscriptions.

## Reading the history

The default interval is 2 minutes. Use `-` and `+` to switch between 2, 5, 15 and 30 minutes and 1 hour. All intervals update once a second. Older settings with `default_minutes = "live"` open at 2 minutes.

The selected time window starts at full width, with empty space for time before startup. Each column covers a fixed interval. At 150 plot columns and 15 minutes, each column averages six seconds of readings. The rightmost interval is live. Completed intervals retain their averages as they scroll left. Changing zoom or terminal width deliberately regroups the raw samples. Restarting clears the in-memory history.

Power shows current watts in the header and accumulated energy (Wh) in the right column. Total, CPU and GPU use elapsed time between raw readings within the visible graph. Missing readings contribute no energy. Zooming or scrolling changes the interval, and reset clears it. Total follows the plotted source, so battery discharge can include devices beyond the CPU and GPU.

CPU, GPU and RAM bars always use a fixed 0–100% axis. Automatic power scaling uses the lowest and highest raw wattage readings since launch. Zoom, resize, history eviction and `r` keep those bounds. Restart the dashboard to clear them. Missing samples do not set bounds. A constant positive power reading sits halfway up the chart. The Memory panel shows RAM bars on the left percentage axis and VRAM dots on the right GB or GiB axis. VRAM tracks its own session minimum and maximum. The hottest RAM temperature appears only when available.

Disk and network each use the larger peak of both directions, with logarithmic height proportional to `log(1 + rate in kB/s)`. In `[scales]`, zero enables automatic scaling for power, disk and network. Positive values retain fixed ceilings for existing configurations.

CPU, GPU, disk and network temperatures overlay the bars across the full plot height. Read load or transfer rate on the left and °C on the right. CPU and GPU temperatures use session extremes. Disk and network temperatures follow visible column averages. Constant temperatures stay centered. Missing readings leave gaps.

On Foot and other terminals reporting SIXEL support and cell dimensions, temperature and memory dots have contrasting outlines on a transparent layer above the bars. Bar colors and fractional heights stay unchanged. In text-only terminals, a partially filled cell retains its bar and omits the dots at that crossing.

## Reset and live process rankings

Press `r` or `R` to discard chart history and start a fresh measurement interval. Zoom and subscription readings are preserved. Chart history stays in memory for up to 3,601 samples.

Outside the charts, the second footer row ranks processes by estimated energy (Wh) over the selected interval. The first row shows any enabled subscription meters. All dashboard rankings sum processes with the same Linux process name before sorting. Chrome’s own crash handlers count toward Chrome. Unrelated programs with identical names may appear together. The CLI keeps individual PIDs.

In a terminal that supports SGR mouse motion, point anywhere in a chart panel. The first footer line (LIVE) ranks current contributors. The second (TOTAL) independently ranks all sampled processes over the displayed interval, including those that have exited. The rankings show the selected duration and indicate partial history while filling. Zoom, reset and quit stay visible during hover. Pressing `+` or `-` pauses rankings for three seconds so you can check the selected interval. All six plots have equal height. Each chart has its own border. Surplus rows provide spacing between charts. The two-line key legend stays on the right, with rankings on the left during hover.

The dashboard samples processes once a second in a background worker, including when the pointer is outside the charts. History stays in RAM with about an hour of samples. Reset clears both histories. Processes are identified by PID, start time and name. Only processes visible to the current user can be included. Very short jobs and connections can fall between samples.

Interval units are CPU core-seconds, equivalent full GPU SM seconds, memory residency in MiB·minutes, disk and TCP bytes transferred, and estimated energy in Wh. Missing samples add no usage. After 30 samples or 8,192 process metric entries, whichever comes first, the monitor compresses the individual readings in RAM and keeps their totals for fast interval changes.

- CPU shows a share of total CPU capacity.
- Hover over the left half of Memory for RAM (RSS, including shared pages) and the right half for VRAM. Both show current MiB and cumulative MiB·min over the selected interval. NVIDIA graphics and compute lists are merged by PID before grouping by process name. Driver allocations and processes without visible owners can make the sum lower than the chart. If only device-wide VRAM is available, the VRAM ranking shows Unavailable. Without a VRAM series the entire panel shows RAM rankings.
- GPU shows NVIDIA streaming multiprocessor utilization for the selected card via NVML, with a fallback to `nvidia-smi pmon` when available.
- Power rankings estimate each app’s share of active CPU package and GPU watts. For each device the dashboard tracks the lowest draw seen at up to 20% load in the last two minutes. It reserves that reading times the unused capacity as estimated background power. Without a low-load reference (including a one-shot CLI sample), it weights current watts by utilization. CPU shares use CPU time. NVIDIA shares use the busiest of compute/graphics, video encoding and video decoding per process. Unobserved activity can remain unassigned. The chart and its Wh totals retain the full readings, so app estimates need not add up to the chart total. Integrated graphics inside CPU package power cannot be attributed separately.
- Disk uses Linux per-process storage I/O counters across devices. It ranks combined reads and writes.
- Network uses changes in non-loopback established TCP socket counters via Linux `SOCK_DIAG`. It ranks combined downloads and uploads. UDP and sockets without a visible owner are excluded.

The rankings can therefore differ from system-wide totals. The monitor requires no additional privileges.

## Sampling limits

System charts keep updating when process data is unavailable. A failed process scan skips the rankings for that sample. A failed socket scan affects only TCP rankings. The affected sampler waits 10 seconds before trying again, then collects a fresh baseline. Skipped time adds no usage. Interval rankings with gaps or shortened history show `partial`.

| Work per sample | Limit |
|---|---|
| Process scan | 25 ms, 2,048 directory entries, 1,024 numeric PIDs including kernel threads |
| TCP dump and owner lookup together | 25 ms across IPv4 and IPv6, 128 datagrams, 2,048 socket records including filtered records |
| TCP owner lookup within that budget | 512 process directories and 8,192 descriptor checks including cached links |

The monitor checks monotonic deadlines between operations. A single kernel call or scheduling delay can run past a deadline. An incomplete scan is discarded. TCP process rankings require SOCK_DIAG. The monitor no longer runs an external `ss -p` scan, which could exceed these limits.

Process history retains up to one hour. Completed blocks share a 12 MiB compressed payload budget and 131,072 slots for process keys and per-metric summaries. Older blocks expire first under heavy process churn. These limits apply to ranking history, not total application memory.

## License

[MIT](LICENSE)
