"""Development only. Check actual headless responses with jsonschema."""

import json
import subprocess
from pathlib import Path

from jsonschema import Draft202012Validator

root = Path(__file__).resolve().parents[1]
spec = json.loads((root / "docs/response.schema.json").read_text())
Draft202012Validator.check_schema(spec)
validator = Draft202012Validator(spec)
for query in (
    "status --interval 0.1",
    "sensors",
    "config show",
    "config validate",
    "doctor",
    "top cpu --interval 0.1",
    "top memory --interval 0.1",
    "top gpu --interval 0.1",
    "top disk --interval 0.1",
    "top network --interval 0.1",
    "top power --interval 0.1",
):
    response = subprocess.check_output([str(root / "activity-charts"), *query.split(), "--json"])
    validator.validate(json.loads(response))
    print(query, "OK")
