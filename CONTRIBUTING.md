# Contributing

Start with [the development notes](AGENTS.md). Keep changes small, include tests and describe which hardware and terminal you used. A simulated sysfs tree is useful for sensor changes. Avoid attaching session files or unredacted process lists to issues.

Use `python3 -B -m unittest -v`. For an optional development environment run `python3 -m venv .venv`, then `.venv/bin/pip install build jsonschema ruff`. Run `.venv/bin/python tools/check-schema.py` and `.venv/bin/ruff format --check src tests tools`.

To package a candidate, run `tools/build`, `.venv/bin/python -m build` and on Arch `tools/arch-package`. Check the generated package contents before distribution. The project is distributed under the MIT license.
