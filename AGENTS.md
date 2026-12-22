# Activity Charts

Use stable Rust for the runtime, installer and power reader. Run from the checkout with `./activity-charts`. Build the native executables with `tools/build`. Never edit dist directly.

- Inspect `src/main.rs` and `docs/response.schema.json` together for CLI changes. Preserve version 1 field names, units, error channels and null semantics.
- Initialize config before importing the terminal renderer. Keep headless commands independent of terminal setup, session logs and desktop focus.
- Keep sample boundaries monotonic, historical column heights fixed and hover rankings live. Share a single process sample per tick across all six panels so interval totals include history before hover.
- Optional subscriptions are off by default. Keep credentials, session JSON, user paths, caches and hardware-specific settings out of releases.
- Run `cargo test --locked`, `tools/build` and `python3 -B -m unittest -v`. The terminal test uses a private pseudo-terminal. For schema validation install jsonschema in an isolated development environment and run `python tools/check-schema.py`.
- Compare `python3 tools/bench.py ./activity-charts` with and without `--hover` after sampling or rendering changes. Record the machine, time window and selected hardware.
- Test installers with temporary HOME, XDG_DATA_HOME and XDG_CONFIG_HOME. Avoid changing a real desktop, installing system services or publishing artifacts during routine tests.
