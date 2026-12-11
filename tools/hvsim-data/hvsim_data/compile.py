"""Compile the Honorverse JSON dataset (data/) into the read-only SQLite
universe artifact (contracts/universe-artifact/schema.sql).

load -> **validate (hard gate)** -> resolve & namespace ids -> insert. Nothing is
compiled from a dataset that fails `hvsim-data validate`: schema, reference and
uniqueness errors stop the build and name the file and id. The artifact is a
derived build output; data/ JSON stays the source of truth.

Fabricated defaults (a class's hyper band and cruise velocity, a junction's nexus
distance) are read from the data files, not written into this code.
Referenced-but-unbuilt systems (wormhole termini, a nation's unbuilt capital) are
stubbed with ``canon = 0`` so the foreign keys hold.
"""

from __future__ import annotations

import argparse
import hashlib
import math
import pathlib
import re
import sqlite3

from hvsim_data import dataset
from hvsim_data.validate import DataError, validate_dataset

_VERSION_RE = re.compile(r"CONTRACT v(\d+\.\d+\.\d+)")


def contract_version(schema_sql: pathlib.Path) -> str:
    """The contract version, read from the DDL's first line -- its one home."""
    first = schema_sql.read_text().splitlines()[0]
    m = _VERSION_RE.search(first)
    if not m:
        raise ValueError(f"{schema_sql}: first line carries no 'CONTRACT vX.Y.Z'")
    return m.group(1)


def _b(v: object) -> int:
    return 1 if v else 0


def _fabricated_bearing_deg(seed_id: str) -> float:
    """Deterministic in-system bearing in [0, 360) from a stable id hash.

    Canon gives the nexus a radial distance, not a direction; the bearing is
    fabricated (canon:false) but frozen — the id never changes, so the same
    junction always lands on the same bearing (like the galactic-frame jitter).
    """
    h = int(hashlib.md5(seed_id.encode()).hexdigest(), 16)
    return (h % 360_000) / 1000.0


def _int(v: object) -> int | None:
    try:
        return int(v)  # type: ignore[arg-type]
    except (TypeError, ValueError):
        return None


def _ns(system_id: str, local_id: str | None) -> str | None:
    """System-namespace a local id (manticore + titan -> manticore:titan)."""
    return None if local_id is None else f"{system_id}:{local_id}"


_SPECTRAL = re.compile(r"^([OBAFGKM])(\d(?:\.\d+)?)?")
# Weber's table gives O, B and A as single representative values; its own note says
# to interpolate a subclass linearly toward the next listed anchor (A -> F0).
_NEXT_ANCHOR = {"O": "B", "B": "A", "A": "F0"}


def hyper_limit_for(spectral_type: str, table: dict[str, float], where: str = "") -> float:
    """Hyper limit (light-minutes) for a spectral type, from Weber's class table.

    Exact keys win ("G2", "Red Giant"). Otherwise the leading class + subclass is
    read off a full type ("M2V" -> M2, "G2.5V" -> G2): F/G/K/M are tabulated per
    subclass, O/B/A are interpolated toward the next anchor per the table's
    interpolation note. Anything else is an error naming the star -- a silent miss
    used to become NULL and then a zero-length run-out in the engine (T2).
    """
    if spectral_type in table:
        return table[spectral_type]
    m = _SPECTRAL.match(spectral_type.strip())
    if m:
        cls, sub = m.group(1), m.group(2)
        if cls in _NEXT_ANCHOR and cls in table:
            if sub is None:
                return table[cls]
            nxt = table.get(_NEXT_ANCHOR[cls])
            if nxt is not None:
                return table[cls] + (nxt - table[cls]) * float(sub) / 10.0
        elif sub is not None and f"{cls}{int(float(sub))}" in table:
            return table[f"{cls}{int(float(sub))}"]
    raise ValueError(
        f"{where or 'star'}: no hyper limit for spectral type {spectral_type!r} "
        "(use a tabulated class such as 'G2' or 'M4V', or 'Red Giant')"
    )


def _distance_from_sol(coords: dict) -> float | None:
    """star_systems.distance_ly is distance from Sol (the contract says so), derived
    from the frame coordinates. The authored `location.distance_ly` is from the
    system's *reference* system and must not land here (T1)."""
    xyz = [coords.get(k) for k in ("x_ly", "y_ly", "z_ly")]
    if any(v is None for v in xyz):
        return None
    return round(math.sqrt(sum(v * v for v in xyz)), 3)


def _load_system(con: sqlite3.Connection, doc: dict, hyper_limits: dict[str, float]) -> None:
    sid = doc["id"]
    binary = doc.get("binary") or {}
    demo = doc.get("demographics") or {}
    coords = doc.get("coordinates") or {}
    con.execute(
        "INSERT INTO star_systems (id,name,star_nation_id,canon,distance_ly,is_binary,"
        "population,population_as_of_pd,coord_x_ly,coord_y_ly,coord_z_ly,coord_canon) "
        "VALUES (?,?,?,?,?,?,?,?,?,?,?,?)",
        (
            sid,
            doc["name"],
            doc.get("star_nation_id"),
            _b(doc.get("canon")),
            _distance_from_sol(coords),
            _b(binary),
            demo.get("total_population"),
            demo.get("as_of_pd"),
            coords.get("x_ly"),
            coords.get("y_ly"),
            coords.get("z_ly"),
            _b(coords.get("canon")),
        ),
    )
    if binary:
        con.execute(
            "INSERT INTO binaries (system_id,eccentricity,barycenter_a_lmin,"
            "barycenter_b_lmin,separation_periastron_lmin,separation_apastron_lmin,"
            "orbital_period_days,canon) VALUES (?,?,?,?,?,?,?,?)",
            (
                sid,
                binary.get("eccentricity"),
                binary.get("barycenter_distance_from_a_lmin"),
                binary.get("barycenter_distance_from_b_lmin"),
                binary.get("separation_periastron_lmin"),
                binary.get("separation_apastron_lmin"),
                binary.get("orbital_period_days"),
                _b(binary.get("canon")),
            ),
        )
    for star in doc.get("stars", []):
        st = star.get("spectral_type")
        hlim = hyper_limit_for(st, hyper_limits, where=f"{sid}:{star['id']}") if st else None
        con.execute(
            "INSERT INTO stars (id,system_id,name,role,spectral_type,mass_solar,"
            "hyper_limit_lmin,canon) VALUES (?,?,?,?,?,?,?,?)",
            (
                _ns(sid, star["id"]),
                sid,
                star["name"],
                star.get("role"),
                st,
                star.get("mass_solar"),
                hlim,
                _b(star.get("canon")),
            ),
        )
    for body in doc.get("bodies", []):
        _insert_body(con, sid, body)
    for belt in doc.get("belts", []):
        orb = belt.get("orbit") or {}
        con.execute(
            "INSERT INTO belts (id,system_id,parent_star_id,after_body_id,name,inner_au,"
            "outer_au,canon,determined) VALUES (?,?,?,?,?,?,?,?,?)",
            (
                _ns(sid, belt["id"]),
                sid,
                _ns(sid, belt.get("parent_star")),
                _ns(sid, belt.get("after_body")),
                belt["name"],
                orb.get("inner_au"),
                orb.get("outer_au"),
                _b(belt.get("canon")),
                _b(orb.get("determined")),
            ),
        )
    for place in doc.get("places", []):
        con.execute(
            "INSERT INTO places (id,system_id,name,type,rides_on_body_id,parent_star_id,"
            "status,canon,valid_from_pd,valid_to_pd,source) VALUES (?,?,?,?,?,?,?,?,?,?,?)",
            (
                _ns(sid, place["id"]),
                sid,
                place["name"],
                place.get("type"),
                _ns(sid, place.get("rides_on")),
                _ns(sid, place.get("parent_star")),
                place.get("status"),
                _b(place.get("canon")),
                place.get("built_pd"),
                place.get("destroyed_pd"),
                place.get("source"),
            ),
        )


def _insert_body(
    con: sqlite3.Connection, sid: str, body: dict, parent_body: str | None = None
) -> None:
    orb = body.get("orbit") or {}
    con.execute(
        "INSERT INTO bodies (id,system_id,parent_star_id,parent_body_id,name,designation,"
        "type,subtype,habitable,capital,orbit_index,canon,orbit_canon,orbit_determined,"
        "a_au,e,i_deg,l_deg,long_peri_deg,long_node_deg,period_days) "
        "VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        (
            _ns(sid, body["id"]),
            sid,
            None if parent_body else _ns(sid, body.get("parent_star")),
            parent_body,
            body["name"],
            body.get("designation"),
            body.get("type", "planet" if parent_body is None else "moon"),
            body.get("subtype"),
            _b(body.get("habitable")),
            _b(body.get("capital")),
            body.get("orbit_index"),
            _b(body.get("canon")),
            _b(orb.get("canon")),
            _b(orb.get("determined")),
            orb.get("a_au"),
            orb.get("e"),
            orb.get("i_deg"),
            orb.get("L_deg"),
            orb.get("long_peri_deg"),
            orb.get("long_node_deg"),
            orb.get("period_days"),
        ),
    )
    for moon in body.get("moons", []):
        if moon.get("named") is False:  # aggregate "N unnamed moons" entry
            continue
        _insert_body(con, sid, moon, parent_body=_ns(sid, body["id"]))


def _load_nation(con: sqlite3.Connection, doc: dict) -> None:
    con.execute(
        "INSERT INTO nations (id,name,short_name,code,color,government,capital_system_id,"
        "capital_planet,capital_city,founded_pd,succeeded_by,canon) "
        "VALUES (?,?,?,?,?,?,?,?,?,?,?,?)",
        (
            doc["id"],
            doc["name"],
            doc.get("short_name"),
            doc["code"],
            doc.get("color"),
            doc.get("government"),
            doc.get("capital_system_id"),
            doc.get("capital_planet"),
            doc.get("capital_city"),
            doc.get("founded_pd"),
            doc.get("succeeded_by"),
            _b(doc.get("canon")),
        ),
    )


def is_warship(c: dict) -> bool:
    """The one warship rule: a class with a navy AND a (military) hull classification.

    Civilian hulls (freighters, liners) carry an operator instead of a navy.
    Compiled into ``ship_classes.warship`` so nothing downstream re-derives it.
    """
    return bool(c.get("navy")) and bool(c.get("hull_classification"))


def _default_max_band(c: dict, defaults: dict) -> int:
    """Inferred (canon:false) max safe hyper band from hyperspace.json class_defaults."""
    table = defaults.get("max_band") or {}
    if is_warship(c):
        hull = (c.get("hull_classification") or "").upper()
        for prefix, band in (table.get("warship_by_hull_prefix") or {}).items():
            if hull.startswith(prefix.upper()):
                return int(band)
        return int(table["warship"])
    if "liner" in (c.get("ship_type") or "").lower():
        return int(table["liner"])
    return int(table["merchant"])


def _load_ship_classes(
    con: sqlite3.Connection, classes: list[dict], nation_id: str, hyper: dict
) -> None:
    ref = hyper["reference_cruise_c"]
    for c in classes:
        acc = c.get("acceleration") or {}
        dim = c.get("dimensions") or {}
        crew = c.get("crew") or {}
        mag = c.get("magazines") or {}
        hyp = c.get("hyper") or {}
        warship = is_warship(c)
        # Real hyper cruise velocity: explicit, else Weber's reference (data).
        cruise = hyp.get("real_cruise_velocity_c")
        if cruise is None:
            cruise = ref["warship"] if warship else ref["merchant"]
        # Authored band wins; otherwise infer (canon:false) from the hull type.
        max_band = hyp.get("max_band")
        band_canon = hyp.get("canon") if max_band is not None else False
        if max_band is None:
            max_band = _default_max_band(c, hyper["class_defaults"])
        con.execute(
            "INSERT INTO ship_classes (id,name,ship_type,hull_classification,navy,"
            "affiliation_nation_id,date_introduced_pd,normal_g,max_g,mass_tons,length_m,"
            "crew_total,missile_pods,max_hyper_band,max_hyper_band_canon,"
            "real_cruise_velocity_c,singleton,code,warship,canon) "
            "VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            (
                c["id"],
                c["name"],
                c.get("ship_type"),
                c.get("hull_classification"),
                c.get("navy"),
                nation_id,
                _int(c.get("date_introduced_pd")),
                acc.get("normal_g"),
                acc.get("max_g"),
                dim.get("mass_tons"),
                dim.get("length_m"),
                crew.get("total"),
                mag.get("missile_pods"),
                int(max_band),
                _b(band_canon),
                cruise,
                _b(c.get("singleton")),
                c["code"],
                _b(warship),
                _b(c.get("canon")),
            ),
        )


def _singleton_class_for(con: sqlite3.Connection, s: dict, nation_id: str, hyper: dict) -> str:
    """Create (and return the id of) an auto singleton class for a classless ship.

    Tooling guard: every ship must resolve to a class. A hull filed without one
    gets its own class (named for the ship, singleton=1) with the merchant
    cruise velocity and a free class code >= 900 within its nation.
    """
    cid = f"{s['id']}-class"
    code = con.execute(
        "SELECT max(900, coalesce(max(code), 0) + 1) FROM ship_classes "
        "WHERE affiliation_nation_id=? AND code >= 900",
        (nation_id,),
    ).fetchone()[0]
    con.execute(
        "INSERT INTO ship_classes (id,name,navy,affiliation_nation_id,real_cruise_velocity_c,"
        "max_hyper_band,singleton,code,warship,canon) VALUES (?,?,?,?,?,?,1,?,0,?)",
        (
            cid,
            f"{s['name']} class",
            s.get("navy"),
            nation_id,
            hyper["reference_cruise_c"]["merchant"],
            _default_max_band({}, hyper["class_defaults"]),
            code,
            _b(s.get("canon")),
        ),
    )
    return cid


def _load_ships(con: sqlite3.Connection, ships: list[dict], nation_id: str, hyper: dict) -> None:
    for s in ships:
        cid = s.get("class_id") or _singleton_class_for(con, s, nation_id, hyper)
        ovr = s.get("overrides") or {}
        con.execute(
            "INSERT INTO ships (id,name,prefix,hull_number,class_id,navy,"
            "affiliation_nation_id,role,status,fate_pd,ovr_max_g,ovr_normal_g,"
            "ovr_max_hyper_band,ovr_real_cruise_velocity_c,hull_code,canon) "
            "VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            (
                s["id"],
                s["name"],
                s.get("prefix"),
                s.get("hull_number"),
                cid,
                s.get("navy"),
                nation_id,
                s.get("role"),
                s.get("status"),
                _int(s.get("fate_pd")),
                ovr.get("max_g"),
                ovr.get("normal_g"),
                _int(ovr.get("max_band")),
                ovr.get("real_cruise_velocity_c"),
                s.get("hull_code"),
                _b(s.get("canon")),
            ),
        )


def _load_hyperspace(con: sqlite3.Connection, doc: dict) -> dict:
    """Load bands, the hyper-limit table and the model row. Returns what later
    loaders need: ``limits`` (class -> lmin), ``reference_cruise_c`` and
    ``class_defaults``."""
    for band in doc.get("bands", []):
        con.execute(
            "INSERT INTO hyperspace_bands (band_order,name,greek,entry_velocity_limit_c,"
            "velocity_multiplier,multiplier_canon,translation_bleed_off_pct,bleed_off_canon,"
            "unattainable,canon) VALUES (?,?,?,?,?,?,?,?,?,?)",
            (
                band.get("order"),
                band.get("name"),
                band.get("greek"),
                band.get("entry_velocity_limit_c"),
                band.get("velocity_multiplier"),
                _b(band.get("multiplier_canon")),
                band.get("translation_bleed_off_pct"),
                _b(band.get("bleed_off_canon")),
                _b(band.get("unattainable")),
                _b(band.get("canon")),
            ),
        )
    model = doc["apparent_velocity_model"]
    ref = model["reference_real_velocity_c"]
    con.execute(
        "INSERT INTO hyperspace_model (id,warship_real_velocity_c,merchant_real_velocity_c,"
        "non_crash_translation_c,alpha_entry_max_velocity_c,canon) VALUES (1,?,?,?,?,?)",
        (
            ref["warship"],
            ref["merchant"],
            model.get("non_crash_translation_velocity_c"),
            model.get("alpha_entry_max_velocity_c"),
            _b(model.get("canon")),
        ),
    )
    hl = doc["hyper_limit"]
    table = hl["by_spectral_class"]
    canon = _b(hl.get("canon"))
    for cls, lim in table.items():
        con.execute(
            "INSERT INTO hyper_limits (spectral_class,limit_lmin,canon) VALUES (?,?,?)",
            (cls, lim, canon),
        )
    return {
        "limits": {k: float(v) for k, v in table.items()},
        "reference_cruise_c": ref,
        "class_defaults": doc["class_defaults"],
    }


def _load_wormholes(con: sqlite3.Connection, doc: dict) -> None:
    default_lh = (doc.get("defaults") or {})["nexus_distance_lighthours"]
    for j in doc.get("junctions", []):
        traffic = j.get("traffic") or {}
        # Nexus in-system location: canon radial distance where given (Manticore's
        # 7 light-hours), the data's fabricated default otherwise, at a fabricated
        # bearing.
        nexus_pos = (j.get("nexus") or {}).get("position") or {}
        dist_lh = nexus_pos.get("distance_from_primary_lighthours")
        nexus_dist_lmin = (dist_lh if dist_lh is not None else default_lh) * 60.0
        con.execute(
            "INSERT INTO wormhole_junctions "
            "(id,name,host_system_id,traffic_intensity,nexus_dist_lmin,nexus_bearing_deg,canon) "
            "VALUES (?,?,?,?,?,?,?)",
            (
                j["id"],
                j.get("name"),
                j.get("host_system_id"),
                traffic.get("mean_queue_depth"),
                nexus_dist_lmin,
                _fabricated_bearing_deg(j["id"]),
                _b(j.get("canon")),
            ),
        )
    for link in dataset.wormhole_links(doc):
        con.execute(
            "INSERT INTO wormhole_links (id,junction_id,from_system_id,to_system_id,"
            "to_terminus_name,distance_ly,transit,canon) VALUES (?,?,?,?,?,?,?,?)",
            (
                link["id"],
                link["junction_id"],
                link["from_system_id"],
                link["to_system_id"],
                link["to_terminus_name"],
                link["distance_ly"],
                link["transit"],
                _b(link["canon"]),
            ),
        )
    tm = doc.get("transit_model") or {}
    if tm:
        coeff = tm.get("coefficients") or {}
        buf = tm.get("safety_buffer") or {}
        con.execute(
            "INSERT INTO transit_model (id,formula,coeff_a,coeff_b,buffer_normal_s,"
            "buffer_emergency_s,canon) VALUES (1,?,?,?,?,?,?)",
            (
                tm.get("formula"),
                coeff.get("A"),
                coeff.get("B"),
                buf.get("normal_seconds"),
                buf.get("emergency_seconds"),
                _b(tm.get("canon")),
            ),
        )


def _stub_missing_systems(con: sqlite3.Connection) -> int:
    """Insert placeholder rows for systems referenced but not yet built.

    Wormhole termini lead to systems nobody has authored yet (``hennesy``), and a
    nation's capital may be unbuilt. A stub keeps the foreign key real; it is
    ``canon = 0`` because nothing about the row is sourced -- its name is its id.
    Nations are never stubbed: validation requires every referenced nation to
    have a ``nations/`` record.
    """
    have = {r[0] for r in con.execute("SELECT id FROM star_systems")}
    refs: set[str] = set()
    for q in (
        "SELECT capital_system_id FROM nations",
        "SELECT host_system_id FROM wormhole_junctions",
        "SELECT from_system_id FROM wormhole_links",
        "SELECT to_system_id FROM wormhole_links",
    ):
        refs |= {r[0] for r in con.execute(q) if r[0]}
    stubs = sorted(refs - have)
    for sid in stubs:
        if sid == "sol":
            # Sol is the galactic frame's origin by definition (it has no system
            # file -- it keeps the JPL ephemeris). Place the stub at (0,0,0) so it
            # appears on the galaxy map; coord_canon=0 (the frame is fabricated).
            con.execute(
                "INSERT INTO star_systems "
                "(id,name,canon,is_binary,coord_x_ly,coord_y_ly,coord_z_ly,coord_canon) "
                "VALUES ('sol','Sol',1,0,0.0,0.0,0.0,0)"
            )
        else:
            con.execute(
                "INSERT INTO star_systems (id,name,canon,is_binary) VALUES (?,?,0,0)", (sid, sid)
            )
    return len(stubs)


def _assign_transponders(con: sqlite3.Connection) -> None:
    """Compute each ship's dotted ``nation.class.hull`` transponder + ``modified``.

    The three codes are authored on the records themselves (nation ``code``,
    class ``code``, ship ``hull_code``); validation has already proven every
    triple unique. ``modified`` is 1 iff the hull carries any ``ovr_*`` override.
    A ship without a ``hull_code`` (only an auto-singleton's lone hull) takes the
    next free hull in its class.
    """
    rows = con.execute(
        "SELECT s.id, s.class_id, n.code, c.code, s.hull_code, s.ovr_max_g, s.ovr_normal_g, "
        "s.ovr_max_hyper_band, s.ovr_real_cruise_velocity_c "
        "FROM ships s JOIN ship_classes c ON s.class_id=c.id "
        "JOIN nations n ON n.id = c.affiliation_nation_id ORDER BY s.class_id, s.id"
    ).fetchall()
    hull_max: dict[str, int] = {}
    for _, cls, _, _, hull, *_ in rows:
        if hull is not None:
            hull_max[cls] = max(hull_max.get(cls, 0), hull)
    for sid, cls, ncode, ccode, hull, *ovr in rows:
        if hull is None:
            hull = hull_max.get(cls, 0) + 1
            hull_max[cls] = hull
        modified = 1 if any(o is not None for o in ovr) else 0
        con.execute(
            "UPDATE ships SET hull_code=?, modified=?, transponder=? WHERE id=?",
            (hull, modified, f"{ncode}.{ccode}.{hull}", sid),
        )
    dups = con.execute(
        "SELECT transponder, count(*) c FROM ships GROUP BY transponder HAVING c > 1"
    ).fetchall()
    if dups:
        raise DataError([f"duplicate transponders: {dups}"])


def _foreign_key_errors(con: sqlite3.Connection) -> list[str]:
    """Name every row that breaks a foreign key, before COMMIT would fail anonymously."""
    out = []
    for table, rowid, parent, _ in con.execute("PRAGMA foreign_key_check").fetchall():
        row = con.execute(f"SELECT * FROM {table} WHERE rowid=?", (rowid,)).fetchone()
        ident = row[0] if row else rowid
        out.append(f"{table} row {ident!r} references a missing {parent} row")
    return out


def compile_universe(data_dir: pathlib.Path, schema_sql: pathlib.Path, out: pathlib.Path) -> dict:
    """Validate, then build the artifact at `out`. Returns table row counts.

    Raises :class:`DataError` (listing every problem, with file and id) if the
    dataset does not validate; nothing is written in that case.
    """
    ds = dataset.load(data_dir)
    validate_dataset(ds, schema_dir=data_dir / "schema")  # raises DataError
    version = contract_version(schema_sql)

    out.parent.mkdir(parents=True, exist_ok=True)
    tmp = out.with_name(out.name + ".tmp")
    if tmp.exists():
        tmp.unlink()
    con = sqlite3.connect(tmp)
    try:
        con.executescript(schema_sql.read_text())  # creates tables (own transaction)
        con.execute("PRAGMA foreign_keys = ON")
        # One deferred transaction: order/circular refs (systems<->nations) are fine
        # as long as everything is consistent by COMMIT.
        con.execute("BEGIN")
        con.execute("PRAGMA defer_foreign_keys = ON")
        con.execute("INSERT INTO schema_meta (version) VALUES (?)", (version,))
        # Hyperspace first: it yields the hyper-limit table and the class defaults.
        assert ds.hyperspace is not None  # validation requires it
        hyper = _load_hyperspace(con, ds.hyperspace.data)
        for doc in ds.systems:
            _load_system(con, doc.data, hyper["limits"])
        for doc in ds.nations:
            _load_nation(con, doc.data)
        for doc in ds.ship_files:
            nid = doc.data["nation_id"]
            _load_ship_classes(con, doc.data.get("classes", []), nid, hyper)
        for doc in ds.ship_files:  # after every class, so cross-file refs resolve
            _load_ships(con, doc.data.get("ships", []), doc.data["nation_id"], hyper)
        if ds.wormholes is not None:
            _load_wormholes(con, ds.wormholes.data)
        stubs = _stub_missing_systems(con)
        _assign_transponders(con)
        if errors := _foreign_key_errors(con):
            raise DataError(errors)
        con.commit()
        counts = {
            t: con.execute(f"SELECT count(*) FROM {t}").fetchone()[0]
            for t in (
                "star_systems",
                "stars",
                "bodies",
                "belts",
                "places",
                "nations",
                "ship_classes",
                "ships",
                "hyperspace_bands",
                "hyperspace_model",
                "hyper_limits",
                "wormhole_junctions",
                "wormhole_links",
            )
        }
    except BaseException:
        con.close()
        tmp.unlink(missing_ok=True)
        raise
    con.close()
    tmp.replace(out)  # a failed build never leaves a half-written artifact behind
    counts["_stubbed_systems"] = stubs
    counts["_version"] = version
    return counts


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="hvsim-data compile")
    parser.add_argument("--data", required=True)
    parser.add_argument("--schema", required=True, help="contracts/universe-artifact/schema.sql")
    parser.add_argument("--out", required=True)
    args = parser.parse_args(argv)

    try:
        counts = compile_universe(
            pathlib.Path(args.data), pathlib.Path(args.schema), pathlib.Path(args.out)
        )
    except DataError as e:
        print(f"compile FAILED ({len(e.problems)} error(s)); nothing written:")
        for p in e.problems:
            print(f"  - {p}")
        return 1
    version = counts.pop("_version")
    stubs = counts.pop("_stubbed_systems")
    print(f"compiled {args.out} (contract {version}); stubbed {stubs} unbuilt systems:")
    for table, n in counts.items():
        print(f"  {table:18} {n}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
