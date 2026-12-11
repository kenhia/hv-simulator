"""FastAPI application factory wiring the domain logic to HTTP + SQLite.

``create_app()`` builds an app with its own engine, session factory, and
``SimClock`` singleton, so tests can inject a temp database and a fixed clock.
For production/Docker, run with uvicorn's factory mode:
``uvicorn --factory hvsim.api.app:create_app``.
"""

from __future__ import annotations

import json
import logging
import os
import threading
from collections.abc import Iterator
from dataclasses import dataclass, replace
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import cast

from fastapi import Depends, FastAPI, HTTPException, Response
from fastapi.responses import RedirectResponse
from fastapi.staticfiles import StaticFiles
from sqlalchemy import select
from sqlalchemy.exc import IntegrityError
from sqlalchemy.orm import Session

from hvsim.clock import SimClock
from hvsim.des import segment_end
from hvsim.ephemeris import AU_M
from hvsim.route import (
    ActiveRoute,
    CycleRule,
    LayoverSpec,
    NotAtOrigin,
    RepeatingRoute,
    Route,
    RouteLeg,
    compile_route,
    compiled_at,
    fly_filed,
    plan_route_multi,
    resolve_fleet_junctions,
    resolve_route,
    route_graph,
    ship_from_transponder,
    simulation_for_route,
    to_filed,
)
from hvsim.route.repeat import CycleWalkTooLong
from hvsim.route.repeat import to_filed as repeating_to_filed
from hvsim.universe import (
    LMIN_M,
    Universe,
    body_positions,
    inter_system_distance,
    resolve_position,
    star_positions,
)

from .db import RouteRow, init_db, make_engine, make_session_factory
from .metrics import CONTENT_TYPE_LATEST
from .metrics import render as render_metrics
from .schemas import (
    AbortOut,
    BandOut,
    BinaryOut,
    BodyOut,
    ClockOut,
    ClockUpdate,
    DistanceOut,
    FiledRouteIn,
    FiledRouteOut,
    FleetEntry,
    FleetOut,
    HealthOut,
    JunctionOut,
    JunctionQueue,
    JunctionQueueEntry,
    NationOut,
    PlaceOut,
    PlanOut,
    PlanRequest,
    RouteOut,
    RouteStatus,
    SegmentOut,
    ShipCatalogEntry,
    StarOut,
    StateOut,
    SystemCoords,
    SystemDetail,
    SystemOut,
    WormholeLinkOut,
)
from .units import accel_out, as_utc, human_duration, position_out, velocity_out

DEFAULT_DB_URL = "sqlite:///hvsim.db"
# What a stored route can raise when it no longer compiles against the artifact.
UNCOMPILABLE = (CycleWalkTooLong, ValueError, KeyError)
log = logging.getLogger(__name__)


@dataclass(frozen=True)
class _FleetResolve:
    """One memoized fleet resolve: the compile + junction fold, and when it holds.

    The expensive half of ``resolved_fleet`` is a pure function of the active
    route-set, so it is cached rather than recomputed per request (#476). ``key``
    fingerprints that route-set -- filing a route or aborting one changes it, which
    is the whole invalidation story. ``valid_from``/``valid_until`` narrow it to the
    span over which the *repeating* routes in the fleet are flying the cycles this
    entry compiled (#59); a fleet of one-shot routes has no bounds, so the entry
    holds until the route-set itself changes.
    """

    key: tuple
    valid_from: datetime | None
    valid_until: datetime | None
    by_tp: dict[str, ActiveRoute]
    servers: dict

    def covers(self, when: datetime) -> bool:
        return (self.valid_from is None or when >= self.valid_from) and (
            self.valid_until is None or when < self.valid_until
        )


def _coords(s: dict) -> SystemCoords | None:
    """A system row's galactic coordinates, or None for an unplaced stub."""
    if s["coord_x_ly"] is None:
        return None
    return SystemCoords(x_ly=s["coord_x_ly"], y_ly=s["coord_y_ly"], z_ly=s["coord_z_ly"])


def _ui_dir() -> Path | None:
    """Locate the built Phase 2.5 SPA (galaxy app), or None if not built.

    ``HVSIM_UI_DIST`` wins (the bundled image sets it); otherwise fall back to the
    repo's ``ui/build`` for local `just ui-build` + run. Returns None when absent,
    so the API runs fine without the front-end built.
    """
    env = os.environ.get("HVSIM_UI_DIST")
    candidates = [Path(env)] if env else []
    candidates.append(Path(__file__).resolve().parents[4] / "ui" / "build")  # repo ui/build
    for c in candidates:
        if (c / "index.html").is_file():
            return c
    return None


def create_app(
    database_url: str | None = None,
    clock: SimClock | None = None,
    dev_clock: bool | None = None,
    universe_db: str | None = None,
) -> FastAPI:
    database_url = database_url or os.environ.get("HVSIM_DB", DEFAULT_DB_URL)
    if dev_clock is None:
        dev_clock = bool(os.environ.get("HVSIM_DEV_CLOCK"))
    universe_db = universe_db or os.environ.get("HVSIM_UNIVERSE_DB")

    engine = make_engine(database_url)
    init_db(engine)
    session_factory = make_session_factory(engine)

    app = FastAPI(
        title="Honorverse Ship Simulator",
        version="0.1.0",
        description=(
            "The hvsim engine: it loads a compiled universe artifact, accepts filed routes "
            "by transponder, and answers where everything is at a time, analytically. "
            "Units are human-facing (km/AU, km/s + fraction of c, g); SI stays internal. "
            "This document is generated from the app (`just openapi`); do not edit it."
        ),
    )
    app.state.clock = clock or SimClock()
    app.state.dev_clock = dev_clock
    # The galaxy artifact. Not configured -> the galaxy endpoints 503 (tests, a bare
    # dev run). Configured but missing -> refuse to start: a deploy that lost its
    # artifact used to come up "healthy" and 503 every galaxy call (#5289, E8).
    if universe_db and not Path(universe_db).exists():
        raise FileNotFoundError(f"HVSIM_UNIVERSE_DB={universe_db!r} does not exist")
    app.state.universe = Universe.open(universe_db) if universe_db else None
    if app.state.universe is not None:
        app.state.universe.check_contract()  # refuse an artifact built for another contract
        route_graph(app.state.universe)  # precompute the static route topology (#64)
    # Memoized fleet resolve (#476). The lock collapses a thundering herd of
    # concurrent pollers onto one compute; it guards nothing mutable, since a
    # _FleetResolve is frozen and its contents are never edited after publication.
    app.state.fleet_resolve = None
    app.state.fleet_failed = {}
    app.state.fleet_resolve_lock = threading.Lock()

    def get_db() -> Iterator[Session]:
        with session_factory() as session:
            yield session

    def get_clock() -> SimClock:
        return app.state.clock

    def resolve_when(at: datetime | None) -> datetime:
        return as_utc(at) if at is not None else app.state.clock.now()

    # --- galaxy routes (transponder-addressed, recompiled from the filed doc) ---

    def require_universe() -> Universe:
        if app.state.universe is None:
            raise HTTPException(503, "galaxy routes need the universe artifact (HVSIM_UNIVERSE_DB)")
        return app.state.universe

    def active_route(session: Session, transponder: str) -> RouteRow | None:
        return session.scalars(
            select(RouteRow).where(RouteRow.transponder == transponder, RouteRow.status == "active")
        ).first()

    def fleet_route(session: Session, transponder: str, when: datetime) -> ActiveRoute:
        """The resolved active route for one ship (404 none, 422 cannot compile)."""
        if active_route(session, transponder) is None:
            raise HTTPException(404, f"no active route for {transponder!r}")
        by_tp, _ = resolved_fleet(session, when)
        if transponder not in by_tp:
            reason = app.state.fleet_failed.get(transponder, "not resolved")
            raise HTTPException(422, f"route for {transponder!r} cannot be compiled: {reason}")
        return by_tp[transponder]

    def route_active(row: RouteRow, when: datetime | None = None) -> ActiveRoute:
        """What ``row`` is flying at ``when`` — the cycle of a repeating route (#59).

        Single-route resolve (phantom traffic only) for the POST echo + the
        at-origin guard. The read paths use resolved_fleet() for real interleaving.
        """
        u = require_universe()
        active = compiled_at(json.loads(row.filed_json), u, when or app.state.clock.now())
        return replace(active, compiled=resolve_route(active.compiled, u, row.transponder))

    def resolved_fleet(session: Session, when: datetime):
        """Resolve every active route together (real-ship interleaving, Sprint 020).

        Returns ``(by_transponder, junction_servers)`` — the resolved
        :class:`ActiveRoute` per ship and the per-junction servers backing the queue
        board. A repeating route contributes the cycle it is flying at ``when``
        (#59). Deterministic in the active fleet + seed.

        **Memoized** (#476): compiling every filed route and folding the junction
        calendar is a pure function of the active route-set (plus, for a repeating
        route, which cycle ``when`` falls in), so a dashboard polling every 5s pays
        for it once per change rather than once per request. Only the per-ship
        ``state(when)`` evaluation downstream is genuinely time-varying, and that
        stays closed-form and per-request. This is a memo of a pure function, not a
        background tick -- the no-loop discipline is unchanged.
        """
        u = require_universe()
        rows = session.scalars(select(RouteRow).where(RouteRow.status == "active")).all()
        # Fingerprint the route-set: a filed, aborted or re-filed route changes it and
        # the next request recomputes. created_at is in the key because filing order
        # decides contested junction slots (#67), so it is an input to the fold.
        key = tuple(sorted((r.id, r.created_at.isoformat(), r.filed_json) for r in rows))

        with app.state.fleet_resolve_lock:
            cached = app.state.fleet_resolve
            if cached is not None and cached.key == key and cached.covers(when):
                return cached.by_tp, cached.servers

            # One route that cannot compile (a repeating loop past MAX_CYCLE_WALK, a
            # body the artifact no longer has) degrades that ship alone; it used to
            # 500 every fleet endpoint (Sprint 044, E3).
            active: list[tuple[str, ActiveRoute]] = []
            failed: dict[str, str] = {}
            for r in rows:
                try:
                    active.append((r.transponder, compiled_at(json.loads(r.filed_json), u, when)))
                except UNCOMPILABLE as e:
                    failed[r.transponder] = f"{type(e).__name__}: {e}"
                    log.warning("route %s for %s cannot compile: %s", r.id, r.transponder, e)
            items = [(a.compiled, tp) for tp, a in active]
            # Filing order decides contested junction slots, so an in-flight ship never
            # loses its place to a ship filed after it departed (Sprint 039, #67).
            filed_at = {r.transponder: r.created_at for r in rows}
            routes, servers = resolve_fleet_junctions(items, u, filed_at=filed_at)
            by_tp = {
                tp: replace(a, compiled=rt) for (tp, a), rt in zip(active, routes, strict=True)
            }

            # This compilation holds while every repeating route stays in the cycle it
            # was compiled for; the tightest bound wins. A one-shot route contributes
            # neither bound -- its compilation does not depend on ``when`` at all.
            starts = [a.valid_from for a in by_tp.values() if a.valid_from is not None]
            ends = [a.valid_until for a in by_tp.values() if a.valid_until is not None]
            app.state.fleet_failed = failed
            app.state.fleet_resolve = _FleetResolve(
                key=key,
                valid_from=max(starts) if starts else None,
                valid_until=min(ends) if ends else None,
                by_tp=by_tp,
                servers=servers,
            )
            return by_tp, servers

    def state_out(active: ActiveRoute, transponder: str, when: datetime) -> StateOut:
        u = require_universe()
        compiled = active.compiled
        st = simulation_for_route(compiled, u).state(when)
        depart, arrival = compiled.depart_at, compiled.arrival
        span = (arrival - depart).total_seconds()
        pct = min(max((when - depart).total_seconds() / span, 0.0), 1.0) if span > 0 else None

        # Straight-line distances to the destination / from the origin body, only when
        # the ship and that body share a frame (heliocentric, same system). Cross-frame
        # (interstellar hyper) legs report None. #72.
        def _dist_km(system: str | None, body: str | None) -> float | None:
            if st.frame != "heliocentric" or st.system is None or system != st.system or not body:
                return None
            p = resolve_position(u, st.system, body, when)
            return None if p is None else (st.position - p).norm() / 1000.0

        return StateOut(
            when=when,
            phase=st.phase,
            segment_seq=st.segment_seq,
            position=position_out(st.position),
            velocity=velocity_out(st.velocity),
            eta=arrival,
            percent_complete=pct,
            destination=compiled.final_body,
            distance_to_destination_km=_dist_km(compiled.final_system, compiled.final_body),
            distance_from_origin_km=_dist_km(
                compiled.route.origin_system, compiled.route.origin_body
            ),
            acceleration=(accel_out(st.acceleration_m_s2) if st.acceleration_m_s2 > 1e-9 else None),
            system=st.system,
            frame=st.frame,
            transponder=transponder,
            queue_position=st.queue_position,
            cycle=active.cycle,
            cycles=active.cycles,
            band=(
                BandOut(
                    order=st.band["band_order"],
                    name=st.band.get("name"),
                    velocity_multiplier=st.band["velocity_multiplier"],
                )
                if st.band
                else None
            ),
        )

    def junction_queue_metrics(session: Session, when: datetime) -> list[tuple[str, int, float]]:
        """(junction_id, real-ship queue depth, longest wait s) per knobbed junction."""
        u = app.state.universe
        if u is None:
            return []
        _, servers = resolved_fleet(session, when)
        out: list[tuple[str, int, float]] = []
        for j in u.wormhole_junctions():
            if j.get("traffic_intensity") is None:
                continue
            server = servers.get(j["id"])
            depth, wait = 0, 0.0
            if server is not None:
                reals = [t for t in server.snapshot(when) if t.transponder is not None]
                depth = len(reals)
                wait = max((t.transit_open - when).total_seconds() for t in reals) if reals else 0.0
            out.append((j["id"], depth, wait))
        return out

    def compiled_route_out(active: ActiveRoute, transponder: str, status: RouteStatus) -> RouteOut:
        compiled = active.compiled
        segments = [
            SegmentOut(
                seq=s.seq,
                kind=s.kind,
                t_start=s.t_start,
                t_end=segment_end(s, s.t_start),  # resolved routes are closed; raises if not
                duration_seconds=s.duration_s,
                duration_human=human_duration(s.duration_s),
                body=s.body or s.system or s.to_system,
            )
            for s in compiled.segments
        ]
        depart, arrival = compiled.depart_at, compiled.arrival
        total = (arrival - depart).total_seconds()
        return RouteOut(
            transponder=transponder,
            status=status,
            origin={"system": compiled.route.origin_system, "body": compiled.route.origin_body},
            depart_at=depart,
            arrival=arrival,
            total_duration_seconds=total,
            total_duration_human=human_duration(total),
            segments=segments,
            cycle=active.cycle,
            cycles=active.cycles,
            warnings=list(compiled.warnings),
        )

    def route_out(row: RouteRow, when: datetime | None = None) -> RouteOut:
        # RouteRow.status is a plain column; its values are exactly RouteStatus's.
        status = cast("RouteStatus", row.status)
        return compiled_route_out(route_active(row, when), row.transponder, status)

    def clock_out() -> ClockOut:
        c = app.state.clock
        return ClockOut(
            now=c.now(),
            rate=c.rate,
            sim_epoch=as_utc(c.sim_epoch),
            real_epoch=as_utc(c.real_epoch),
            dev_controls_enabled=app.state.dev_clock,
        )

    # --- routes -----------------------------------------------------------------

    @app.get("/", include_in_schema=False)
    def root() -> RedirectResponse:
        """The galaxy app lives at /ui (the Phase 1 Sol map that was here is gone)."""
        return RedirectResponse("/ui/")

    @app.get("/health", response_model=HealthOut)
    def health() -> HealthOut:
        return HealthOut(status="ok")

    @app.get("/systems", response_model=list[SystemOut])
    def list_systems() -> list[SystemOut]:
        """Star systems in the loaded universe artifact (empty if none loaded)."""
        u = app.state.universe
        if u is None:
            return []
        return [
            SystemOut(
                id=s["id"],
                name=s["name"],
                star_nation_id=s["star_nation_id"],
                is_binary=bool(s["is_binary"]),
                distance_ly=s["distance_ly"],
                coordinates=_coords(s),
            )
            for s in u.systems()
        ]

    @app.get("/junctions", response_model=list[JunctionOut])
    def list_junctions() -> list[JunctionOut]:
        u = app.state.universe
        if u is None:
            return []
        out = []
        for j in u.wormhole_junctions():
            pos = u.junction_nexus_position(j["id"])
            # nexus_position: the host-system in-system point (km+AU) the ship runs
            # out to and holds while queued; the UI draws the ⚲ marker there.
            out.append(JunctionOut(**j, nexus_position=position_out(pos) if pos else None))
        return out

    @app.get("/junctions/{junction_id}/queue", response_model=JunctionQueue)
    def get_junction_queue(
        junction_id: str, at: datetime | None = None, session: Session = Depends(get_db)
    ) -> JunctionQueue:
        """The transit queue at a junction (the "you are #3" board).

        Folds the whole active fleet, then snapshots the junction's occupants at
        ``at``: real ships (by transponder) and the phantom traffic ahead of them
        (``transponder == null``), ordered front-first with positions + transit ETAs.
        """
        when = resolve_when(at)
        u = require_universe()
        junction = u.wormhole_junction(junction_id)
        if junction is None:
            raise HTTPException(404, f"unknown junction {junction_id!r}")
        _, servers = resolved_fleet(session, when)
        server = servers.get(junction_id)
        entries = []
        if server is not None:
            for position, t in enumerate(server.snapshot(when), start=1):
                entries.append(
                    JunctionQueueEntry(
                        transponder=t.transponder,
                        position=position,
                        mass_tons=t.mass_tons,
                        transit_eta=t.transit_open,
                    )
                )
        return JunctionQueue(
            junction_id=junction_id,
            when=when,
            traffic_intensity=junction.get("traffic_intensity"),
            entries=entries,
        )

    @app.get("/nations", response_model=list[NationOut])
    def get_nations() -> list[NationOut]:
        """Every nation's transponder code, names and map colour (contract v0.6.0+)."""
        u = app.state.universe
        if u is None:
            return []
        return [
            NationOut(
                id=n["id"],
                code=n["code"],
                name=n["name"],
                short_name=n.get("short_name") or n["name"],
                color=n.get("color"),
            )
            for n in u.nations()
        ]

    @app.get("/wormholes", response_model=list[WormholeLinkOut])
    def list_wormholes() -> list[WormholeLinkOut]:
        """Wormhole links (the route-graph edges)."""
        u = app.state.universe
        return [] if u is None else [WormholeLinkOut(**lk) for lk in u.wormhole_links()]

    @app.get("/systems/{a}/distance/{b}", response_model=DistanceOut)
    def system_distance(a: str, b: str) -> DistanceOut:
        u = app.state.universe
        if u is None:
            raise HTTPException(404, "no universe loaded")
        return DistanceOut(from_=a, to=b, **inter_system_distance(u, a, b))

    @app.get("/systems/{system_id}", response_model=SystemDetail)
    def system_detail(system_id: str, at: datetime | None = None) -> SystemDetail:
        """One system's catalog detail: stars (with in-system positions), hyper-limit
        ring radius, binary. ``at`` syncs star positions with /bodies on a time-scrub."""
        u = require_universe()
        s = u.system(system_id)
        if s is None:
            raise HTTPException(404, f"unknown system {system_id!r}")
        hl = u.hyper_limit_lmin(system_id)
        # Binary-aware placement: a single star sits at the origin, a binary's stars
        # at their barycentre offsets.
        spos = star_positions(u, system_id, resolve_when(at))
        binary = u.binary(system_id)
        return SystemDetail(
            id=s["id"],
            name=s["name"],
            star_nation_id=s["star_nation_id"],
            is_binary=bool(s["is_binary"]),
            distance_ly=s["distance_ly"],
            coordinates=_coords(s),
            primary_hyper_limit_lmin=hl,
            primary_hyper_limit_au=(hl * LMIN_M / AU_M) if hl is not None else None,
            stars=[
                StarOut(
                    id=st["id"],
                    name=st.get("name"),
                    role=st.get("role"),
                    spectral_type=st.get("spectral_type"),
                    mass_solar=st.get("mass_solar"),
                    hyper_limit_lmin=st.get("hyper_limit_lmin"),
                    position=position_out(spos[st["id"]]) if st["id"] in spos else None,
                )
                for st in u.stars(system_id)
            ],
            binary=BinaryOut(**binary) if binary else None,
        )

    @app.get("/systems/{system_id}/places", response_model=list[PlaceOut])
    def system_places(system_id: str, at: datetime | None = None) -> list[PlaceOut]:
        """Stations / forts / nexus in a system; ride-on places carry a position."""
        u = app.state.universe
        if u is None or u.system(system_id) is None:
            raise HTTPException(404, f"unknown system {system_id!r}")
        positions = body_positions(u, system_id, resolve_when(at))
        out = []
        for p in u.places(system_id):
            ride = p.get("rides_on_body_id")
            pos = positions.get(ride) if ride else None
            out.append(
                PlaceOut(
                    id=p["id"],
                    name=p.get("name"),
                    type=p.get("type"),
                    rides_on_body_id=ride,
                    position=position_out(pos) if pos is not None else None,
                )
            )
        return out

    @app.get("/systems/{system_id}/bodies", response_model=list[BodyOut])
    def system_bodies(system_id: str, at: datetime | None = None) -> list[BodyOut]:
        """Placeable body positions in a system at a time (km + AU)."""
        u = app.state.universe
        if u is None or u.system(system_id) is None:
            raise HTTPException(404, f"unknown system {system_id!r}")
        when = resolve_when(at)
        names = {b["id"]: b for b in u.bodies(system_id)}
        out = []
        for bid, vec in sorted(body_positions(u, system_id, when).items()):
            b = names.get(bid, {})
            out.append(
                BodyOut(
                    id=bid,
                    name=b.get("name", bid),
                    type=b.get("type"),
                    parent_star_id=b.get("parent_star_id"),  # group planets by star (binaries)
                    position=position_out(vec),
                )
            )
        return out

    @app.get("/metrics", include_in_schema=False)
    def metrics(session: Session = Depends(get_db)) -> Response:
        """Prometheus exposition for the galaxy fleet (every ship with an active route).

        Ships are labelled by transponder (``ship_id``) and name. Rebuilt on the
        galaxy fleet in Sprint 044; it used to cover only the Phase 1 Sol ships.
        """
        when = app.state.clock.now()
        u = app.state.universe
        states: list[tuple[str, str, StateOut]] = []
        bodies_total = 0
        if u is not None:
            by_tp, _ = resolved_fleet(session, when)
            for tp, active in sorted(by_tp.items()):
                eff = u.effective_ship_by_transponder(tp) or {}
                states.append((tp, eff.get("name") or tp, state_out(active, tp, when)))
            bodies_total = sum(len(u.bodies(s["id"])) for s in u.systems())
        junctions = junction_queue_metrics(session, when)
        body = render_metrics(states, when, app.state.clock.rate, bodies_total, junctions)
        return Response(body, media_type=CONTENT_TYPE_LATEST)

    @app.post("/plan", response_model=PlanOut)
    def plan(body: PlanRequest) -> PlanOut:
        """Plan a multi-destination route → a filed-route doc + a compiled preview.

        Computed, not filed: the UI previews this, then POSTs ``filed`` to
        ``/fleet/routes`` to commit. No min-layover is added here (UI policy).
        """
        u = require_universe()
        ship = u.ship_by_transponder(body.ship)
        if ship is None:
            raise HTTPException(404, f"no ship with transponder {body.ship!r}")
        if not body.waypoints:
            raise HTTPException(422, "at least one waypoint is required")
        depart = as_utc(body.depart_at) if body.depart_at else app.state.clock.now()
        waypoints = [(w.system, w.body, timedelta(seconds=w.layover_s)) for w in body.waypoints]
        try:
            route = plan_route_multi(
                u, ship["id"], body.origin.system, body.origin.body, waypoints, depart
            )
            # Resolve wormhole queue(s) so the preview's segment durations are fixed
            # (phantom traffic, seeded by transponder) — same as the read paths.
            compiled = resolve_route(compile_route(route, u), u, body.ship)
        except ValueError as e:
            raise HTTPException(422, str(e)) from e
        return PlanOut(
            filed=FiledRouteOut.model_validate(to_filed(route, body.ship)),
            route=compiled_route_out(ActiveRoute(compiled), body.ship, "planned"),
        )

    @app.post("/fleet/routes", response_model=RouteOut, status_code=201)
    def file_route(body: FiledRouteIn, session: Session = Depends(get_db)) -> RouteOut:
        u = require_universe()
        if u.ship_by_transponder(body.ship) is None:
            raise HTTPException(404, f"no ship with transponder {body.ship!r}")
        depart = as_utc(body.depart_at) if body.depart_at else app.state.clock.now()
        # The stored document comes from the route package's own serializers, the
        # same ones the planner and from_filed round-trip through (#5290), rather
        # than a second hand-built copy of each schema here.
        ship = ship_from_transponder(u, body.ship)
        legs = [
            RouteLeg(lg.mode, lg.to_system, lg.to_body, timedelta(seconds=lg.layover_s))
            for lg in body.legs
        ]
        if body.repeat is None:
            route = Route(ship, body.origin.system, body.origin.body, legs, depart)
            doc = to_filed(route, body.ship)
        else:
            # A loop the ship lives on: the legs are one cycle, and the per-stop
            # layover ranges supersede their fixed layover_s (#59).
            rep = body.repeat
            layovers = [LayoverSpec(r.min_s, r.max_s) for r in rep.layovers] or [
                LayoverSpec.fixed(lg.layover_s) for lg in body.legs
            ]
            doc = repeating_to_filed(
                RepeatingRoute(
                    ship=ship,
                    transponder=body.ship,
                    origin_system=body.origin.system,
                    origin_body=body.origin.body,
                    legs=legs,
                    start_at=depart,
                    layovers=layovers,
                    seed=rep.seed,
                    cycles=rep.cycles,
                    rules=tuple(CycleRule(r.every, r.stop, r.layover_s) for r in rep.rules),
                )
            )
        existing = active_route(session, body.ship)
        current = None
        if existing is not None:
            try:
                current = simulation_for_route(route_active(existing).compiled, u)
            except UNCOMPILABLE:
                current = None  # a route that cannot compile must not block its fix

        try:
            fly_filed(doc, u, current=current, now=app.state.clock.now(), dev=app.state.dev_clock)
        except NotAtOrigin as e:
            raise HTTPException(409, str(e)) from e
        except ValueError as e:
            raise HTTPException(422, str(e)) from e
        # Supersede + insert in one transaction. The flush puts the UPDATE ahead of
        # the INSERT, which the one-active-route index needs; a concurrent filing
        # that got in first makes this commit fail on that index -> 409 (E5).
        try:
            if existing is not None:  # "abort the current plan, accept the new one"
                existing.status = "superseded"
                session.flush()
            row = RouteRow(
                transponder=body.ship,
                status="active",
                filed_json=json.dumps(doc),
                depart_at=depart,
                created_at=datetime.now(UTC),
            )
            session.add(row)
            session.commit()
        except IntegrityError as e:
            session.rollback()
            raise HTTPException(
                409, f"{body.ship} was re-filed concurrently; fetch its route and retry"
            ) from e
        # Echo the cycle that was *filed* (cycle 1), not whatever is flying now.
        return route_out(row, when=depart)

    @app.get("/fleet/{transponder}/state", response_model=StateOut)
    def get_route_state(
        transponder: str, at: datetime | None = None, session: Session = Depends(get_db)
    ) -> StateOut:
        when = resolve_when(at)
        return state_out(fleet_route(session, transponder, when), transponder, when)

    @app.get("/fleet/{transponder}/route", response_model=RouteOut)
    def get_fleet_route(
        transponder: str, at: datetime | None = None, session: Session = Depends(get_db)
    ) -> RouteOut:
        """The active route's compiled segments (for the UI's Ship Timeline).

        From the fleet-wide resolve, so its times agree with ``/fleet/{tp}/state``
        when real ships share a junction, and at ``at`` so a time-scrub shows the
        cycle flying then (Sprint 044, E1).
        """
        when = resolve_when(at)
        active = fleet_route(session, transponder, when)
        return compiled_route_out(active, transponder, "active")

    @app.delete("/fleet/{transponder}/route", response_model=AbortOut)
    def abort_route(transponder: str, session: Session = Depends(get_db)) -> AbortOut:
        row = active_route(session, transponder)
        if row is None:
            raise HTTPException(404, f"no active route for {transponder!r}")
        row.status = "aborted"
        session.commit()
        return AbortOut(transponder=transponder, status="aborted")

    @app.get("/fleet/ships", response_model=list[ShipCatalogEntry])
    def fleet_ships(session: Session = Depends(get_db)) -> list[ShipCatalogEntry]:
        """The galaxy ship catalog (for the Flight Planner's picker).

        ``under_way`` is phase-based (a ship that has *arrived* is at rest and
        re-fileable, not under way); ``location_*`` is its current navigable point,
        so the planner can prefill the origin.
        """
        u = require_universe()
        when = app.state.clock.now()
        by_tp, _ = resolved_fleet(session, when)
        nav: dict[str, tuple[str | None, str | None] | None] = {
            tp: simulation_for_route(a.compiled, u).navigable_location(when)
            for tp, a in by_tp.items()
        }
        out: list[ShipCatalogEntry] = []
        for s in u.ships():
            tp = s.get("transponder")
            if not tp:
                continue
            cls = u.ship_class(s["class_id"]) or {}
            loc = nav.get(tp)  # None => no route OR in motion
            under_way = tp in by_tp and loc is None
            out.append(
                ShipCatalogEntry(
                    transponder=tp,
                    name=s["name"],
                    nation_code=tp.split(".")[0],
                    ship_class=cls.get("name"),
                    military=bool(cls.get("warship")),  # the compiler's one warship rule
                    under_way=under_way,
                    location_system=loc[0] if loc else None,
                    location_body=loc[1] if loc else None,
                )
            )
        return out

    @app.get("/fleet", response_model=FleetOut)
    def get_fleet(at: datetime | None = None, session: Session = Depends(get_db)) -> FleetOut:
        when = resolve_when(at)
        u = require_universe()
        by_tp, _ = resolved_fleet(session, when)  # fleet-level resolve -> real interleaving
        filed = {
            r.transponder: r.created_at
            for r in session.scalars(select(RouteRow).where(RouteRow.status == "active")).all()
        }
        entries = []
        for transponder, active in by_tp.items():
            st = state_out(active, transponder, when)
            eff = u.effective_ship_by_transponder(transponder) or {}
            entries.append(
                FleetEntry(
                    transponder=transponder,
                    ship=eff.get("name") or transponder,
                    phase=st.phase,
                    system=st.system,
                    eta=st.eta,
                    percent_complete=st.percent_complete,
                    queue_position=st.queue_position,
                    filed_at=filed.get(transponder),
                    cycle=st.cycle,
                    cycles=st.cycles,
                )
            )
        return FleetOut(when=when, ships=entries)

    @app.get("/clock", response_model=ClockOut)
    def get_clock_state() -> ClockOut:
        return clock_out()

    @app.put("/clock", response_model=ClockOut)
    def update_clock(body: ClockUpdate) -> ClockOut:
        if not app.state.dev_clock:
            raise HTTPException(403, "clock controls are disabled (set HVSIM_DEV_CLOCK)")
        c = app.state.clock
        if body.rate is not None:
            c.set_rate(body.rate)
        if body.jump_to is not None:
            c.jump_to(as_utc(body.jump_to))
        if body.advance_seconds is not None:
            c.advance(timedelta(seconds=body.advance_seconds))
        return clock_out()

    # Phase 2.5 galaxy SPA (if built): served same-origin at /ui; / redirects here.
    ui_dir = _ui_dir()
    if ui_dir is not None:
        app.mount("/ui", StaticFiles(directory=ui_dir, html=True), name="ui")

    return app
