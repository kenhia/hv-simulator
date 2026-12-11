"""The golden-state parity harness (korg #5282): the engine still reproduces it.

Runs against the **real compiled artifact** (``build/universe.db``, built by
``just artifact`` in ``just check``), not the synthetic fixture the other tests
use. A failure here means the engine's output changed: if that was intended (a
data change, a physics fix), regenerate with ``just golden`` and review the diff.
"""

import json
from pathlib import Path

import pytest

from hvsim.golden import build, compare, default_artifact, default_golden
from hvsim.universe import Universe


@pytest.fixture(scope="module")
def artifact() -> Universe:
    path = Path(default_artifact())
    if not path.exists():
        pytest.fail(f"no compiled artifact at {path}: run `just artifact` (part of `just check`)")
    return Universe.open(str(path))


def test_engine_reproduces_the_golden_state(artifact: Universe):
    expected = json.loads(default_golden().read_text())
    actual = json.loads(json.dumps(build(artifact)))  # same JSON round-trip as the file
    diffs = compare(expected, actual)
    assert not diffs, "golden state drifted (`just golden` to regenerate):\n" + "\n".join(
        diffs[:40]
    )


def test_golden_marks_every_junction_case_as_an_intended_break():
    doc = json.loads(default_golden().read_text())
    for route in doc["routes"]:
        crosses = any(s["kind"] == "wormhole_queue" for s in route["segments"])
        assert (route["parity"] == "intended-break") == crosses, route["name"]
        if crosses:
            assert "§6.6" in route["intended_break"] and "§6.2" in route["intended_break"]
    assert all(f["parity"] == "intended-break" for f in doc["fleet"])
    assert any(r["parity"] == "exact" for r in doc["routes"])


def test_golden_times_are_integer_microseconds():
    doc = json.loads(default_golden().read_text())
    for route in doc["routes"]:
        for seg in route["segments"]:
            assert isinstance(seg["t_start_us"], int)
        for st in route["states"]:
            assert isinstance(st["t_us"], int)


def test_unplaced_system_is_not_a_hyper_hub(artifact: Universe):
    """Regression: a wormhole terminus with no coordinates had 0-ly hyper edges."""
    doc = json.loads(default_golden().read_text())
    for plan in doc["plans"]:
        for leg in plan["filed"]["legs"]:
            if leg["mode"] == "hyper":
                assert artifact.coordinates(leg["to_system"]) is not None, plan
