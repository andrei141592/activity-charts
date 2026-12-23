# Agent interface v1

Run these commands directly, without opening the dashboard or allocating a terminal.

```sh
activity-charts --version
activity-charts doctor --json
activity-charts sensors --json
activity-charts status --json --interval 1
activity-charts top cpu --json --limit 5 --interval 1
activity-charts config validate --json
activity-charts config show --json
```

A successful query prints a single JSON object to stdout with `schema_version`, `command` and `data`. Validate against [response.schema.json](response.schema.json). Diagnostics go to stderr. With `--json`, input and configuration errors use exit 2 and operating system errors use exit 1. Both include `error` and `code`. An interrupted query exits 130. Missing optional sensors produce nulls and warnings, with exit 0. Check the warnings even after success.

| Query | Meaning |
| --- | --- |
| status | Current gauges and counter deltas. The sampling interval defaults to one second and accepts 0.1–60 seconds. |
| top | Descending process contributions for cpu, gpu, power, memory, disk or network. Default limit 10. Read `available`, `unit` and `estimated` before using the numbers. |
| doctor | Installed version, configuration path, selected devices and coverage warnings. |
| sensors | Discovered devices, automatic selections, temperature sources, GPU backend and CPU power reader freshness. |
| config show | Effective settings with defaults and any user overrides applied. |
| config validate | Syntax and supported values. `defaults` is true if the default config is absent. An explicit missing ACTIVITY_CONFIG path is an error. |

Usage percentages range from 0 to 100. Transfer rates use decimal MB/s. Memory rankings use bytes of resident memory. CPU percentages use total machine capacity. GPU rankings use NVIDIA SM utilization where available. TCP and storage rankings sum both directions across visible processes. The power source is `battery`, `cpu_gpu_sum`, `partial` or `unavailable`. Only battery discharge represents system draw. Per-process watts are estimates.

If a [sampling limit](../README.md#sampling-limits) is exceeded, the affected `top` query returns `available: false` and an empty process list. System-wide measurements remain independent.

The CLI queries the host independently of the dashboard. It does not retrieve session history, launch a GUI or poll subscription providers. JSON can contain process names and local paths. Review output before sharing it.

## Example

```sh
activity-charts status --json | jq '.data | {cpu, gpu, power}'
activity-charts top memory --json --limit 3 | jq '.data.processes'
ACTIVITY_CONFIG="$PWD/activity.example.toml" activity-charts config validate --json
```
