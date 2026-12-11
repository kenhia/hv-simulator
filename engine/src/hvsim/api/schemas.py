"""Pydantic v2 request/response models — the API's human-unit contract.

Internally everything is SI (metres, m/s); these schemas carry km + AU for
positions, km/s + fraction of c for velocity, g for acceleration, and durations
as seconds + a human string. Raw SI never appears in a response.
"""

from __future__ import annotations

from datetime import datetime
from typing import Literal

from pydantic import BaseModel, ConfigDict, Field

from hvsim.des import Frame, Phase, SegmentKind

# --- vocabularies ----------------------------------------------------------------
# Closed sets, so the generated OpenAPI carries them as enums and the UI's generated
# types can be exhaustive (#5290). Phase, SegmentKind and Frame are the engine's own
# types (hvsim.des), re-exported here so the contract cannot drift from them.
# A filed route's lifecycle (RouteRow.status), plus "planned" for a /plan preview.
RouteStatus = Literal["active", "superseded", "aborted", "planned"]
# A filed leg's travel mode (hvsim.route.RouteLeg.mode).
LegMode = Literal["nspace", "hyper", "wormhole"]
# How /systems/{a}/distance/{b} got its number.
DistanceMethod = Literal["wormhole-canon", "frame", "unknown"]


class Vector3(BaseModel):
    x: float
    y: float
    z: float


# --- requests -------------------------------------------------------------------


class ClockUpdate(BaseModel):
    rate: float | None = Field(default=None, ge=0)  # 0 = frozen (dev pause)
    jump_to: datetime | None = None
    advance_seconds: float | None = None


class FiledLegIn(BaseModel):
    mode: LegMode
    to_system: str
    to_body: str | None = None
    layover_s: float = Field(default=0.0, ge=0)


class FiledOriginIn(BaseModel):
    system: str
    body: str


class NationOut(BaseModel):
    id: str
    code: int  # transponder nation code (the first transponder component)
    name: str
    short_name: str  # for boards and filters
    color: str | None  # "#rrggbb" map colour


class ShipCatalogEntry(BaseModel):
    transponder: str
    name: str
    nation_code: str  # first transponder component
    ship_class: str | None
    military: bool  # class is a warship (navy + hull) -> drives the UI min-layover rule
    under_way: bool  # in motion now (can't re-file without 409); arrived ≠ under way
    location_system: str | None  # current navigable point (for origin prefill), if at rest
    location_body: str | None


class PlanWaypoint(BaseModel):
    system: str
    body: str
    layover_s: float = Field(default=0.0, ge=0)


class PlanRequest(BaseModel):
    """Plan a multi-destination route to preview (not file). Ship by transponder."""

    ship: str
    origin: FiledOriginIn
    waypoints: list[PlanWaypoint]
    depart_at: datetime | None = None


class LayoverRangeIn(BaseModel):
    """One stop's layover range on a repeating route (equal bounds == fixed)."""

    min_s: float = Field(ge=0)
    max_s: float = Field(ge=0)


class CycleRuleIn(BaseModel):
    """Override a stop's layover on every N-th cycle ("every 5th trip, 12 h")."""

    every: int = Field(ge=1)
    stop: int = Field(ge=0)
    layover_s: float = Field(ge=0)


class RepeatIn(BaseModel):
    """Turn a filed route into a loop the ship lives on (Sprint 039, #59).

    ``layovers`` is index-aligned with the legs and supersedes their ``layover_s``;
    ``cycles`` is null for forever. The last leg must return to the origin.
    """

    layovers: list[LayoverRangeIn] = Field(default_factory=list)
    cycles: int | None = Field(default=None, ge=1)
    seed: int = 0
    rules: list[CycleRuleIn] = Field(default_factory=list)


class FiledRouteIn(BaseModel):
    """A planner-produced filed route (the nav-planner JSON body). Ship by transponder.

    With ``repeat`` set, the legs describe **one cycle** of a repeating itinerary
    rather than a one-shot trip, and the route is filed as a repeating route.
    """

    model_config = {"extra": "ignore"}  # ignore the doc's "schema" marker
    ship: str  # transponder (nation.class.hull)
    origin: FiledOriginIn
    legs: list[FiledLegIn] = Field(min_length=1)
    depart_at: datetime | None = None
    repeat: RepeatIn | None = None


# --- responses ------------------------------------------------------------------

# A response always carries every field, defaulted or not, so the contract marks
# them all required; without this the generated UI types would read `x?: T | null`
# for every field that happens to have a default.
OUT = ConfigDict(json_schema_serialization_defaults_required=True)


class PositionOut(BaseModel):
    km: Vector3
    au: Vector3
    distance_from_sun_km: float
    distance_from_sun_au: float


class VelocityOut(BaseModel):
    km_s: Vector3
    speed_km_s: float
    fraction_c: float


class BandOut(BaseModel):
    """The active hyperspace band (set only during a hyper_cruise leg)."""

    order: int
    name: str | None
    velocity_multiplier: float  # apparent = velocity_multiplier x real velocity


class AccelOut(BaseModel):
    """Current felt acceleration (real). Null at rest / while coasting."""

    m_s2: float
    km_s2: float
    g: float


class StateOut(BaseModel):
    model_config = OUT
    when: datetime
    phase: Phase
    segment_seq: int | None
    position: PositionOut
    velocity: VelocityOut
    eta: datetime | None  # overall arrival
    percent_complete: float | None
    destination: str | None
    distance_to_destination_km: float | None
    distance_from_origin_km: float | None = None  # from the origin body (co-frame only)
    acceleration: AccelOut | None = None  # current felt accel (null at rest/coast)
    subjective_time_delta_s: float | None = None  # reserved (relativity deferred)
    # Cross-system context (Sprint 018). system is None on an interstellar leg.
    system: str | None = None
    frame: Frame = "heliocentric"
    transponder: str | None = None
    queue_position: int | None = None  # set while phase == "queued" (1 == next to transit)
    # Repeating routes (#59): the cycle being flown (1-based) out of `cycles` (null
    # == forever). Both null for a one-shot route.
    cycle: int | None = None
    cycles: int | None = None
    # Set only in hyper: velocity (above) is the *apparent* speed; real = apparent /
    # band.velocity_multiplier. Lets the UI show "0.382c real · 1640c apparent (Zeta)".
    band: BandOut | None = None


class SegmentOut(BaseModel):
    seq: int
    kind: SegmentKind
    t_start: datetime
    t_end: datetime
    duration_seconds: float
    duration_human: str
    body: str | None = None


class RouteOut(BaseModel):
    model_config = OUT
    transponder: str
    status: RouteStatus
    origin: FiledOriginIn
    depart_at: datetime
    arrival: datetime
    total_duration_seconds: float
    total_duration_human: str
    segments: list[SegmentOut]
    # For a repeating route these are the *active cycle's* segments (#59).
    cycle: int | None = None
    cycles: int | None = None
    # Data the artifact lacks that the compiler papered over (Sprint 044, E6).
    warnings: list[str] = []


class FiledLegOut(BaseModel):
    mode: LegMode
    to_system: str
    to_body: str | None
    layover_s: float


class FiledRouteOut(BaseModel):
    """The ``hvsim.filed-route/v1`` document (``hvsim.route.to_filed``), verbatim.

    ``depart_at`` stays the ISO string the document carries rather than a datetime,
    so the preview echoes exactly the bytes that will be stored when it is filed.
    """

    model_config = ConfigDict(populate_by_name=True)
    schema_: str = Field(alias="schema")  # "hvsim.filed-route/v1"
    ship: str  # transponder
    origin: FiledOriginIn
    depart_at: str
    legs: list[FiledLegOut]


class PlanOut(BaseModel):
    """A planned (not filed) route: the filed-route doc to POST + a compiled preview."""

    filed: FiledRouteOut  # POST this to /fleet/routes to commit
    route: RouteOut  # compiled preview (segments + ETA)


class FleetEntry(BaseModel):
    model_config = OUT
    transponder: str
    ship: str
    phase: Phase
    system: str | None
    eta: datetime | None
    percent_complete: float | None
    queue_position: int | None = None  # set while phase == "queued" (1 == next to transit)
    filed_at: datetime | None = None  # when the route was filed (for board sort)
    cycle: int | None = None  # repeating routes: the cycle in flight (1-based)
    cycles: int | None = None  # ... out of this many (null == forever)


class FleetOut(BaseModel):
    when: datetime
    ships: list[FleetEntry]


class JunctionQueueEntry(BaseModel):
    transponder: str | None  # None = phantom (background) traffic
    position: int  # 1 == next to transit
    mass_tons: float
    transit_eta: datetime


class JunctionQueue(BaseModel):
    model_config = OUT
    junction_id: str
    when: datetime
    traffic_intensity: float | None = None  # the junction's mean-queue-depth knob
    entries: list[JunctionQueueEntry]


class SystemCoords(BaseModel):
    """A placed system's galactic-frame coordinates (light-years, Sol origin)."""

    x_ly: float
    y_ly: float
    z_ly: float


class SystemOut(BaseModel):
    """One row of ``GET /systems``."""

    id: str
    name: str
    star_nation_id: str | None
    is_binary: bool
    distance_ly: float | None
    coordinates: SystemCoords | None  # null => not placed (a stub)


class BinaryOut(BaseModel):
    """A binary system's orbit (the artifact's ``binaries`` row)."""

    system_id: str
    eccentricity: float | None
    barycenter_a_lmin: float | None
    barycenter_b_lmin: float | None
    separation_periastron_lmin: float | None
    separation_apastron_lmin: float | None
    orbital_period_days: float | None
    canon: int


class JunctionOut(BaseModel):
    """One wormhole junction (the artifact's ``wormhole_junctions`` row + its nexus)."""

    id: str
    name: str
    host_system_id: str | None
    traffic_intensity: float | None  # mean phantom queue depth; null = no queue modelled
    nexus_dist_lmin: float | None
    nexus_bearing_deg: float | None
    canon: int
    # The host-system in-system point (km+AU) a ship runs out to and holds at while
    # queued; the UI draws the junction marker there. Null with no nexus distance.
    nexus_position: PositionOut | None


class WormholeLinkOut(BaseModel):
    """One route-graph edge (the artifact's ``wormhole_links`` row)."""

    id: str
    junction_id: str | None
    from_system_id: str
    to_system_id: str | None  # null: a terminus to an as-yet-unidentified system
    to_terminus_name: str | None
    distance_ly: float | None
    transit: str | None  # "instant" for a true wormhole
    discovered_pd: int | None
    canon: int


class BodyOut(BaseModel):
    """A placeable body's position in its system at a time."""

    id: str
    name: str
    type: str | None
    parent_star_id: str | None  # which star it orbits (groups planets in a binary)
    position: PositionOut


class DistanceOut(BaseModel):
    model_config = ConfigDict(populate_by_name=True)
    from_: str = Field(alias="from")
    to: str
    distance_ly: float | None
    method: DistanceMethod


class HealthOut(BaseModel):
    status: Literal["ok"]


class AbortOut(BaseModel):
    transponder: str
    status: Literal["aborted"]


class StarOut(BaseModel):
    model_config = OUT
    id: str
    name: str | None
    role: str | None
    spectral_type: str | None
    mass_solar: float | None
    hyper_limit_lmin: float | None
    # In-system position (km+AU), barycenter-centred. A binary's stars sit at their
    # mass-ratio offsets; a single star sits at the origin. None if not computable.
    position: PositionOut | None = None


class SystemDetail(BaseModel):
    id: str
    name: str
    star_nation_id: str | None
    is_binary: bool
    distance_ly: float | None
    coordinates: SystemCoords | None  # null => not placed
    primary_hyper_limit_lmin: float | None
    primary_hyper_limit_au: float | None  # the ring radius the system view draws
    stars: list[StarOut]
    binary: BinaryOut | None


class PlaceOut(BaseModel):
    model_config = OUT
    id: str
    name: str | None
    type: str | None
    rides_on_body_id: str | None
    # Position (km+AU) when the place rides a body; null for free-floating / nexus.
    position: PositionOut | None = None


class ClockOut(BaseModel):
    now: datetime
    rate: float
    sim_epoch: datetime
    real_epoch: datetime
    dev_controls_enabled: bool
