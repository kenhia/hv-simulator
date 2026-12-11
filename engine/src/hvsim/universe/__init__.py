"""universe — load the compiled SQLite universe artifact and place bodies.

Read-only access to the artifact (built by the universe-compiler from data/), plus
binary-aware positions: a system's frame is centred on its barycenter; binary
stars orbit it (mass-ratio split of a Keplerian relative orbit); planets orbit
their parent star; moons their parent body. All pure functions over the artifact.
Sol is an ordinary system here (contract v0.7.0): its planets carry JPL elements
with per-century rates, which :func:`_kepler_offset_m` propagates.
"""

from __future__ import annotations

import math
import sqlite3
import threading
from datetime import datetime

from hvsim.ephemeris.kepler import AU_M, _orbital_to_xyz, days_since_j2000
from hvsim.kinematics import Vec3

#: The universe-artifact contract this engine reads. The version's one home is the
#: first line of contracts/universe-artifact/schema.sql; a test pins this constant to
#: it, and the service refuses to start on an artifact built for another version.
CONTRACT_VERSION = "0.10.0"


class ContractMismatch(RuntimeError):
    """The artifact was compiled for a different contract version than this engine."""


LMIN_M = 1.798754748e10  # 1 light-minute in metres
LY_M = 9.460730472580800e15  # 1 light-year in metres


class Universe:
    """Read-only handle to a compiled universe artifact.

    A single ``sqlite3.Connection`` is **not safe for concurrent use** across
    threads (even with ``check_same_thread=False``): interleaved cursors return
    wrong/empty rows. FastAPI runs sync endpoints in a threadpool, so the artifact
    is opened **per thread** — each thread lazily gets its own read-only connection
    (read-only ⇒ no write contention, full read concurrency). ``open(path)`` uses
    this; a directly-supplied connection (tests/CLI, single-threaded) is used as-is.
    """

    def __init__(self, con: sqlite3.Connection | None = None, path: str | None = None) -> None:
        self._path = path
        self._local = threading.local()
        self._direct = con
        if con is not None:
            con.row_factory = sqlite3.Row

    @classmethod
    def open(cls, path: str) -> Universe:
        # Per-thread connections opened lazily (see class docstring) — thread-safe.
        return cls(path=path)

    @property
    def con(self) -> sqlite3.Connection:
        """The connection for the current thread (or the direct one, if supplied)."""
        if self._direct is not None:
            return self._direct
        con = getattr(self._local, "con", None)
        if con is None:
            con = sqlite3.connect(f"file:{self._path}?mode=ro", uri=True, check_same_thread=False)
            con.row_factory = sqlite3.Row
            self._local.con = con
        return con

    def contract_version(self) -> str | None:
        row = self.con.execute("SELECT version FROM schema_meta").fetchone()
        return row[0] if row else None

    def check_contract(self) -> None:
        """Raise :class:`ContractMismatch` unless the artifact is this engine's contract."""
        found = self.contract_version()
        if found != CONTRACT_VERSION:
            raise ContractMismatch(
                f"universe artifact {self._path or '(connection)'} is contract {found!r}; "
                f"this engine reads {CONTRACT_VERSION!r} -- rebuild it with `just compile-data`"
            )

    def nations(self) -> list[dict]:
        return [dict(r) for r in self.con.execute("SELECT * FROM nations ORDER BY code")]

    def systems(self) -> list[dict]:
        return [dict(r) for r in self.con.execute("SELECT * FROM star_systems ORDER BY id")]

    def system(self, system_id: str) -> dict | None:
        r = self.con.execute("SELECT * FROM star_systems WHERE id=?", (system_id,)).fetchone()
        return dict(r) if r else None

    def stars(self, system_id: str) -> list[dict]:
        return [
            dict(r) for r in self.con.execute("SELECT * FROM stars WHERE system_id=?", (system_id,))
        ]

    def binary(self, system_id: str) -> dict | None:
        r = self.con.execute("SELECT * FROM binaries WHERE system_id=?", (system_id,)).fetchone()
        return dict(r) if r else None

    def bodies(self, system_id: str) -> list[dict]:
        return [
            dict(r)
            for r in self.con.execute("SELECT * FROM bodies WHERE system_id=?", (system_id,))
        ]

    def places(self, system_id: str) -> list[dict]:
        """Stations / forts / nexus in a system (places table)."""
        return [
            dict(r)
            for r in self.con.execute(
                "SELECT * FROM places WHERE system_id=? ORDER BY id", (system_id,)
            )
        ]

    def wormhole_junctions(self) -> list[dict]:
        return [dict(r) for r in self.con.execute("SELECT * FROM wormhole_junctions ORDER BY id")]

    def wormhole_junction(self, junction_id: str) -> dict | None:
        r = self.con.execute(
            "SELECT * FROM wormhole_junctions WHERE id=?", (junction_id,)
        ).fetchone()
        return dict(r) if r else None

    def junction_nexus_position(
        self, junction_id: str, when: datetime | None = None
    ) -> Vec3 | None:
        """The junction's nexus point in its host system's heliocentric frame (m).

        ``nexus_dist_lmin * unit(nexus_bearing_deg)`` in the in-system XY plane
        (Z~0, like other in-system placement). The radial distance is canon where
        known (Manticore = 7 light-hours); the bearing is fabricated (canon:false).
        None if the junction is unknown or carries no nexus distance. ``when`` is
        accepted for call-site symmetry — the nexus is static (barycenter-relative).
        """
        j = self.wormhole_junction(junction_id)
        if j is None or j.get("nexus_dist_lmin") is None:
            return None
        dist_m = j["nexus_dist_lmin"] * LMIN_M
        bearing = math.radians(j.get("nexus_bearing_deg") or 0.0)
        return Vec3(dist_m * math.cos(bearing), dist_m * math.sin(bearing), 0.0)

    def wormhole_links(self) -> list[dict]:
        return [dict(r) for r in self.con.execute("SELECT * FROM wormhole_links ORDER BY id")]

    # -- Hyperspace / wormhole model (the travel parameters, read from data) ----

    def hyperspace_bands(self) -> list[dict]:
        return [
            dict(r) for r in self.con.execute("SELECT * FROM hyperspace_bands ORDER BY band_order")
        ]

    def hyperspace_band(self, band_order: int) -> dict | None:
        r = self.con.execute(
            "SELECT * FROM hyperspace_bands WHERE band_order=?", (band_order,)
        ).fetchone()
        return dict(r) if r else None

    def transit_model(self) -> dict | None:
        r = self.con.execute("SELECT * FROM transit_model WHERE id=1").fetchone()
        return dict(r) if r else None

    def hyperspace_model(self) -> dict | None:
        r = self.con.execute("SELECT * FROM hyperspace_model WHERE id=1").fetchone()
        return dict(r) if r else None

    def ships(self) -> list[dict]:
        """All ships in the artifact (catalog), ordered by transponder."""
        return [dict(r) for r in self.con.execute("SELECT * FROM ships ORDER BY transponder, id")]

    def ship(self, ship_id: str) -> dict | None:
        r = self.con.execute("SELECT * FROM ships WHERE id=?", (ship_id,)).fetchone()
        return dict(r) if r else None

    def ship_class(self, class_id: str) -> dict | None:
        r = self.con.execute("SELECT * FROM ship_classes WHERE id=?", (class_id,)).fetchone()
        return dict(r) if r else None

    def effective_ship(self, ship_id: str) -> dict | None:
        """A ship's effective stats = class values with ship overrides applied.

        Resolves COALESCE(ship.ovr_*, class.*) for the engine-relevant fields, so
        a hull with an upgrade/mod/damage shadows its class. Returns None if the
        ship (or its class) is missing.
        """
        s = self.ship(ship_id)
        if s is None:
            return None
        c = self.ship_class(s["class_id"]) or {}

        def eff(ovr_key: str, class_key: str):
            return s[ovr_key] if s.get(ovr_key) is not None else c.get(class_key)

        return {
            "id": s["id"],
            "name": s["name"],
            "class_id": s["class_id"],
            "transponder": s.get("transponder"),
            "modified": s.get("modified"),
            "max_g": eff("ovr_max_g", "max_g"),
            "normal_g": eff("ovr_normal_g", "normal_g"),
            "max_hyper_band": eff("ovr_max_hyper_band", "max_hyper_band"),
            "real_cruise_velocity_c": eff("ovr_real_cruise_velocity_c", "real_cruise_velocity_c"),
            "mass_tons": c.get("mass_tons"),
        }

    def transponder(self, ship_id: str) -> str | None:
        """The ship's display transponder ``nation.class.hull`` (None if unknown)."""
        s = self.ship(ship_id)
        return s.get("transponder") if s else None

    def ship_by_transponder(self, transponder: str) -> dict | None:
        """The ship squawking ``transponder`` (display ``nation.class.hull``)."""
        r = self.con.execute("SELECT * FROM ships WHERE transponder=?", (transponder,)).fetchone()
        return dict(r) if r else None

    def effective_ship_by_transponder(self, transponder: str) -> dict | None:
        """Resolve a transponder straight to its hull's effective technical data."""
        s = self.ship_by_transponder(transponder)
        return self.effective_ship(s["id"]) if s else None

    def hyper_limit_lmin(self, system_id: str) -> float | None:
        """The primary star's hyper limit (light-minutes)."""
        r = self.con.execute(
            "SELECT hyper_limit_lmin FROM stars WHERE system_id=? "
            "ORDER BY (role='primary') DESC LIMIT 1",
            (system_id,),
        ).fetchone()
        return r[0] if r and r[0] is not None else None

    def coordinates(self, system_id: str) -> tuple[float, float, float] | None:
        """A system's galactic-frame coordinates (ly); Sol is the origin."""
        return _coords(self, system_id)

    def wormhole_link_between(self, a: str, b: str) -> dict | None:
        """The wormhole link directly connecting systems ``a`` and ``b``, if any."""
        r = self.con.execute(
            "SELECT * FROM wormhole_links "
            "WHERE (from_system_id=? AND to_system_id=?) OR (from_system_id=? AND to_system_id=?) "
            "LIMIT 1",
            (a, b, b, a),
        ).fetchone()
        return dict(r) if r else None


def format_transponder(nation: int, ship_class: int, hull: int) -> str:
    """The display transponder string ``nation.class.hull`` (modified is engine-only)."""
    return f"{nation}.{ship_class}.{hull}"


def parse_transponder(transponder: str) -> tuple[int, int, int]:
    """Parse ``nation.class.hull`` into integer components."""
    parts = transponder.split(".")
    if len(parts) != 3:
        raise ValueError(f"malformed transponder {transponder!r} (want nation.class.hull)")
    nation, ship_class, hull = (int(p) for p in parts)
    return nation, ship_class, hull


def _coords(u: Universe, system_id: str) -> tuple[float, float, float] | None:
    """A system's galactic-frame coordinates (ly); Sol is the origin by construction."""
    s = u.system(system_id)
    if s and s.get("coord_x_ly") is not None:
        return (s["coord_x_ly"], s["coord_y_ly"], s["coord_z_ly"])
    return None


def inter_system_distance(u: Universe, a: str, b: str) -> dict:
    """Distance (ly) between two systems: canon wormhole-link span if directly
    linked, else the frame-derived Euclidean distance. method records which."""
    row = u.con.execute(
        "SELECT distance_ly FROM wormhole_links "
        "WHERE (from_system_id=? AND to_system_id=?) OR (from_system_id=? AND to_system_id=?) "
        "LIMIT 1",
        (a, b, b, a),
    ).fetchone()
    if row and row[0] is not None:
        return {"distance_ly": row[0], "method": "wormhole-canon"}
    ca, cb = _coords(u, a), _coords(u, b)
    if ca and cb:
        d = math.sqrt(sum((x - y) ** 2 for x, y in zip(ca, cb, strict=True)))
        return {"distance_ly": round(d, 3), "method": "frame"}
    return {"distance_ly": None, "method": "unknown"}


def _kepler_offset_m(body: dict, when: datetime) -> Vec3:
    """Position of a body relative to its primary, from its orbit row (metres).

    Two element forms (contract v0.7.0):

    - **with rates** (``l_deg_cy`` set — JPL's approximate elements, i.e. Sol): every
      element is propagated linearly per Julian century from J2000 and the mean
      motion is ``l_deg_cy``; ``period_days`` is ignored. The arithmetic is JPL's
      published algorithm, step for step.
    - **fixed elements** (everything else): the mean longitude advances at
      ``360 / period_days`` per day.
    """
    if body.get("l_deg_cy") is not None:
        t = days_since_j2000(when) / 36525.0
        a = body["a_au"] + (body.get("a_au_cy") or 0.0) * t
        e = (body["e"] or 0.0) + (body.get("e_cy") or 0.0) * t
        incl = math.radians((body["i_deg"] or 0.0) + (body.get("i_deg_cy") or 0.0) * t)
        node_deg = (body["long_node_deg"] or 0.0) + (body.get("long_node_deg_cy") or 0.0) * t
        node = math.radians(node_deg)
        long_peri = (body["long_peri_deg"] or 0.0) + (body.get("long_peri_deg_cy") or 0.0) * t
        arg_peri = math.radians(long_peri) - node
        mean_long = (body["l_deg"] or 0.0) + body["l_deg_cy"] * t
        mean_anom = math.radians(((mean_long - long_peri + 180.0) % 360.0) - 180.0)
        x, y, z = _orbital_to_xyz(a, e, incl, arg_peri, node, mean_anom)
        return Vec3(x * AU_M, y * AU_M, z * AU_M)

    period = body["period_days"] or 0.0
    n = 360.0 / period if period else 0.0
    mean_long = (body["l_deg"] or 0.0) + n * days_since_j2000(when)
    long_peri = body["long_peri_deg"] or 0.0
    mean_anom = math.radians(((mean_long - long_peri + 180.0) % 360.0) - 180.0)
    node = math.radians(body["long_node_deg"] or 0.0)
    arg_peri = math.radians(long_peri) - node
    x, y, z = _orbital_to_xyz(
        body["a_au"],
        body["e"] or 0.0,
        math.radians(body["i_deg"] or 0.0),
        arg_peri,
        node,
        mean_anom,
    )
    return Vec3(x * AU_M, y * AU_M, z * AU_M)


def star_positions(u: Universe, system_id: str, when: datetime) -> dict[str, Vec3]:
    """Star positions in the system (barycenter-centred) frame, in metres."""
    stars = u.stars(system_id)
    binb = u.binary(system_id)
    if binb and len(stars) >= 2:
        primary = next((s for s in stars if s["role"] == "primary"), stars[0])
        secondary = next((s for s in stars if s["role"] == "secondary"), stars[1])
        a_sep_m = ((binb["barycenter_a_lmin"] or 0.0) + (binb["barycenter_b_lmin"] or 0.0)) * LMIN_M
        e = binb["eccentricity"] or 0.0
        m_a = primary["mass_solar"] or 1.0
        m_b = secondary["mass_solar"] or 1.0
        m_tot = m_a + m_b
        a_sep_au = a_sep_m / AU_M
        period_days = binb["orbital_period_days"] or (365.25 * math.sqrt(a_sep_au**3 / m_tot))
        mean_anom = math.radians((360.0 / period_days * days_since_j2000(when)) % 360.0)
        rx, ry, rz = _orbital_to_xyz(a_sep_m, e, 0.0, 0.0, 0.0, mean_anom)  # A->B vector
        return {
            primary["id"]: Vec3(-rx * m_b / m_tot, -ry * m_b / m_tot, -rz * m_b / m_tot),
            secondary["id"]: Vec3(rx * m_a / m_tot, ry * m_a / m_tot, rz * m_a / m_tot),
        }
    return {s["id"]: Vec3(0.0, 0.0, 0.0) for s in stars}


def body_positions(u: Universe, system_id: str, when: datetime) -> dict[str, Vec3]:
    """All placeable bodies' positions (metres) in the system frame at `when`.

    Bodies without a determined orbit (e.g. moons this phase) are skipped.
    """
    spos = star_positions(u, system_id, when)
    out: dict[str, Vec3] = {}
    for bd in u.bodies(system_id):
        if not bd["orbit_determined"] or bd["a_au"] is None:
            continue
        offset = _kepler_offset_m(bd, when)
        if bd["parent_body_id"]:
            base = out.get(bd["parent_body_id"])
            if base is None:
                continue
        else:
            base = spos.get(bd["parent_star_id"], Vec3(0.0, 0.0, 0.0))
        out[bd["id"]] = base + offset
    return out


def qualify_body(system_id: str, body_id: str) -> str:
    """The artifact id for a body: ``system:body``. A bare id is qualified by ``system_id``.

    Body and place ids are system-namespaced in the artifact; filed routes and the
    UI have long written Sol's bodies bare (``earth``), so a bare id is read as a
    body of the system it is resolved in -- for every system, not only Sol.
    """
    return body_id if ":" in body_id else f"{system_id}:{body_id}"


def resolve_position(
    u: Universe | None, system_id: str, body_id: str, when: datetime
) -> Vec3 | None:
    """Position (metres, system frame) of a body -- or a place riding one -- at ``when``.

    A place with ``rides_on_body_id`` (a station) resolves to its body's position.
    None when the id names nothing placeable in ``system_id``.
    """
    if u is None:
        return None
    key = qualify_body(system_id, body_id)
    positions = body_positions(u, system_id, when)
    if key in positions:
        return positions[key]
    for place in u.places(system_id):
        if place["id"] == key and place.get("rides_on_body_id"):
            return positions.get(place["rides_on_body_id"])
    return None
