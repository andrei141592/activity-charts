# Contributing

Start with [the development notes](AGENTS.md). Keep changes small, include tests and describe which hardware and terminal you used. A simulated sysfs tree is useful for sensor changes. Avoid attaching session files or unredacted process lists to issues.

Install stable Rust with Cargo, rustfmt and Clippy. Python is used for black-box integration tests, schema validation and benchmarks only.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
tools/build
python3 -B -m unittest -v
python3 -m venv .venv
.venv/bin/pip install jsonschema
.venv/bin/python tools/check-schema.py
```

On Arch, run `tools/arch-package` and inspect the generated package before distribution. The project is distributed under the MIT license.
