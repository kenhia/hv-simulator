"""Every canon distance, bound, direction and neighbour relation recorded in
Sprints 046-049 (and kept by the Sprint 053 re-fit) holds in the committed frame.

These were scratch checks in each canon batch; since the re-fit they are a gate,
so a later placement cannot silently break one. Directions are loose: within one
compass arc (67.5 deg) of the canon word. See docs/placement-source-of-truth.md.
"""

from __future__ import annotations

import json
import math
import pathlib

import pytest

DATA = pathlib.Path(__file__).resolve().parents[3] / "data"


def _load() -> tuple[dict[str, tuple[float, float, float]], dict[str, str | None]]:
    pos: dict[str, tuple[float, float, float]] = {}
    nation: dict[str, str | None] = {}
    for p in (DATA / "systems").glob("*.json"):
        s = json.loads(p.read_text())
        c = s["coordinates"]
        pos[s["id"]] = (c["x_ly"], c["y_ly"], c["z_ly"])
        nation[s["id"]] = s.get("star_nation_id")
    return pos, nation


P, NATION = _load()
WIND = {"E": 0, "NE": 45, "N": 90, "NW": 135, "W": 180, "SW": -135, "S": -90, "SE": -45}


def _d(a: str, b: str) -> float:
    return math.dist(P[a], P[b])


def _bearing(frm: str, to: str) -> float:
    return math.degrees(math.atan2(P[to][2] - P[frm][2], P[to][0] - P[frm][0]))


DISTANCES = [
    # 047 canon distances
    ("manticore", "sol", "=", 512),
    ("gregor", "manticore", "=", 180),
    ("gregor", "new-berlin", "=", 49),
    ("haven", "manticore", "=", 300),
    ("trevors-star", "manticore", "=", 210),
    ("basilisk", "manticore", "=", 210),
    ("yeltsins-star", "manticore", "=", 31),
    ("endicott", "manticore", "=", 38),
    ("casca", "yeltsins-star", "=", 22),
    ("sigma-draconis", "sol", "=", 40),
    ("hennesy", "manticore", "=", 712),
    ("terra-haute", "hennesy", "=", 25),
    ("mq-l-1792-46a", "manticore", "=", 612),
    ("lynx", "mq-l-1792-46a", "=", 4),
    ("matapan", "manticore", "=", 472),
    ("tiberian", "manticore", "=", 300),
    ("barnett", "haven", "=", 127),
    ("asgard", "durandel", "=", 332),
    ("joshua", "erewhon", "=", 359),
    ("sasebo", "erewhon", "=", 859),
    ("monica", "lynx", "=", 270),
    ("meyers", "monica", "=", 60),
    ("mesa", "monica", "=", 221),
    ("montana", "mesa", "=", 210),
    ("spindle", "montana", "=", 82.5),
    ("split", "spindle", "=", 60.6),
    ("new-tuscany", "meyers", "=", 360),
    ("new-tuscany", "sol", ">", 500),
    ("split", "montana", ">", 120),
    ("poul", "maya", "=", 40),
    ("sprague", "maya", "=", 40),
    ("robert", "maya", "=", 60),
    ("isaac", "maya", "=", 100),
    ("murray", "maya", "=", 130),
    # 048
    ("tequila", "haven", "<", 55),
    ("cerberus", "barnett", ">", 168),
    ("cerberus", "trevors-star", ">", 135),
    ("secour", "zanzibar", ">", 150),
    ("san-miguel", "new-tuscany", "<", 130),
    ("celebrant", "tillerman", "=", 400),
    ("celebrant", "nuncio", "=", 75),
    ("templar", "yildun", "=", 135),
    ("templar", "sol", "=", 69.5),
    ("yildun", "sol", "=", 183),
    ("idaho", "sol", "~", 190),
    ("idaho", "sigma-draconis", "~", 150),
    ("visigoth", "sigma-draconis", "=", 60),
    ("mcintosh", "meyers", "=", 50),
    ("kumang", "montana", "=", 64),
    ("mobius", "montana", "=", 190),
    ("felix", "mannerheim", "=", 10),
    ("darius", "felix", "=", 130),
    ("lytton", "sasebo", "~", 4),
    ("mannerheim", "maya", "=", 500),
    # 049
    ("zoraster", "marsh", "=", 24),
    ("roulette", "sigma-draconis", "=", 63),
    ("roulette", "sol", ">", 100),
]


@pytest.mark.parametrize(("a", "b", "op", "v"), DISTANCES)
def test_canon_distance(a: str, b: str, op: str, v: float) -> None:
    x = _d(a, b)
    ok = {"<": x < v, ">": x > v, "=": abs(x - v) < 0.6, "~": abs(x - v) < 0.06 * v}[op]
    assert ok, f"{a}-{b} is {x:.1f} ly, canon {op}{v}"


DIRECTIONS = [
    ("hancock", "manticore", "NE"),
    ("seaford-nine", "hancock", "NE"),
    ("yorik", "alizon", "N"),
    ("manticore", "alizon", "S"),
    ("zanzibar", "alizon", "E"),
    ("minette", "manticore", "E"),
    ("elric", "manticore", "SE"),
    ("zuckerman", "manticore", "SE"),
    ("zuckerman", "yeltsins-star", "SE"),
    ("aphid", "manticore", "N"),
    ("aphid", "basilisk", "SW"),
    ("hannahs-star", "manticore", "N"),
    ("seabring", "trevors-star", "NE"),
    ("tahlman", "trevors-star", "NE"),
    ("kay", "maya", "NW"),
    ("degenhart", "maya", "W"),
    ("sherkhan", "maya", "SW"),
    ("limbo", "maya", "SW"),
    ("johanson", "maya", "S"),
    ("meroa", "maya", "S"),
    ("ajax", "maya", "S"),
    ("aral", "maya", "S"),
    ("dockhorn", "maya", "S"),
    ("tiberian", "degenhart", "N"),
    ("meroa", "johanson", "E"),
    ("limbo", "johanson", "W"),
    ("aral", "johanson", "S"),
    ("marsh", "new-berlin", "N"),
    ("sherkhan", "limbo", "N"),
    ("ajax", "limbo", "SW"),
    ("johanson", "limbo", "E"),
    ("limbo", "sherkhan", "S"),
    ("ajax", "sherkhan", "S"),
    ("dockhorn", "meroa", "S"),
    ("kay", "tiberian", "N"),
    ("kay", "congo", "S"),
    # 047 canon directions + Asgard borders + Erewhon
    ("poul", "maya", "NW"),
    ("sprague", "maya", "NW"),
    ("isaac", "maya", "NE"),
    ("robert", "maya", "SE"),
    ("murray", "maya", "SE"),
    ("midgard", "asgard", "N"),
    ("manticore", "asgard", "E"),
    ("durandel", "asgard", "NE"),
    ("matapan", "asgard", "NW"),
    ("erewhon", "manticore", "E"),
    ("erewhon", "haven", "S"),
    ("candor", "manticore", "E"),
    ("mannerheim", "maya", "S"),
    ("mq-l-1792-46a", "manticore", "SW"),
    ("matapan", "manticore", "W"),
    ("trevors-star", "manticore", "E"),
    ("haven", "manticore", "NE"),
]


@pytest.mark.parametrize(("a", "b", "w"), DIRECTIONS)
def test_canon_direction(a: str, b: str, w: str) -> None:
    x = _bearing(b, a)
    assert abs((x - WIND[w] + 180) % 360 - 180) <= 67.5, f"{a} is at {x:.1f} deg from {b}, not {w}"


def _nearest(t: str, pool: list[str] | None = None) -> list[str]:
    return [o for _, o in sorted((_d(t, o), o) for o in (pool or P) if o != t)]


def test_canon_neighbours() -> None:
    quad = [k for k, v in NATION.items() if v == "star-empire-of-manticore"]
    assert _nearest("kumang", quad)[0] == "montana"  # SI4: Montana is its closest
    cluster = [
        "rembrandt", "dresden", "marian", "pequod", "prairie", "redoubt", "mainwaring",
        "talbott", "zale", "howard", "saltash", "celebrant", "tillerman", "nuncio",
        "spindle", "split", "montana", "kumang", "san-miguel", "new-tuscany",
    ]  # fmt: skip
    assert _nearest("monica", cluster)[0] == "tillerman"  # physically closest to Monica
    assert _nearest("seabring")[0] == "tahlman" and _nearest("tahlman")[0] == "seabring"
    assert _nearest("ajax")[0] == "lima"


def test_no_two_systems_collide() -> None:
    names = sorted(P)
    closest = min(_d(a, b) for i, a in enumerate(names) for b in names[i + 1 :])
    assert closest > 3.0
