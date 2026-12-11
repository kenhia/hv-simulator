"""The segment/event/mode model — closed kinds with exhaustive dispatch.

This is the seam the rest of Phase 2 grows from. The dispatch is intentionally
exhaustive: an unrecognised kind raises rather than silently doing nothing — the
Python stand-in for the compile-time ``match`` exhaustiveness an eventual Rust
port would give us.

Two functions define a segment's behaviour:

- :func:`segment_end` resolves *when* a segment ends. Closed segments carry a
  fixed ``t_end``; this is the **resolver seam** — an open-ended segment (the
  Phase 2c wormhole queue) leaves ``t_end`` unset and a resolver fixes it at
  arrival. No resolver exists yet, so an open-ended segment raises.
- :func:`evaluate` answers *where the ship is* within an active segment.

Segment kinds (Sprint 014 added the two inter-system kinds):

- ``transit`` — closed-form n-space run (brachistochrone/coast) in a system frame.
- ``layover`` — holding station at a body (tracks the moving body).
- ``hyper_cruise`` — straight-line interstellar leg at a band's apparent velocity,
  expressed in the galactic frame.
- ``wormhole_queue`` — waiting in a junction's transit queue (Sprint 019); an
  open-ended segment fixed by the fleet queue resolver. Reports phase ``queued``
  with a queue position; the ship holds at the nexus in the origin system (its
  in-system point, ``Segment.nexus_pos``, once it has run out there — Sprint 037).
- ``wormhole_transit`` — near-instant junction translation; reports arrival in
  the destination system.
"""

from __future__ import annotations

from collections.abc import Callable
from datetime import datetime
from typing import Any, Literal, get_args

from hvsim.kinematics import ZERO, Vec3

# The closed set of segment kinds. Each addition must extend the dispatch below
# too, or evaluation raises. The API contract's enum is this type (#5290).
SegmentKind = Literal["transit", "layover", "hyper_cruise", "wormhole_queue", "wormhole_transit"]
SEGMENT_KINDS: tuple[SegmentKind, ...] = get_args(SegmentKind)

# What a ship is doing at an instant: one per segment kind as :func:`evaluate`
# reports it, plus the two states outside any segment (Simulation.state).
Phase = Literal[
    "predeparture",
    "transit",
    "layover",
    "hyper_cruise",
    "queued",
    "wormhole_transit",
    "arrived",
]
# The frame a position is reported in: per-system heliocentric, or galactic.
Frame = Literal["heliocentric", "galactic"]

# A position resolver maps (system_id, body_id, when) -> heliocentric Vec3 (m).
BodyResolver = Callable[[str, str, datetime], Vec3]


class UnknownSegmentKind(Exception):
    """A segment carried a kind not in :data:`SEGMENT_KINDS`."""


class OpenEndedSegment(Exception):
    """A segment with no fixed ``t_end`` was reached but no resolver can fix it.

    The structural placeholder for the Phase 2c wormhole-queue resolver: the
    model admits open-ended boundaries, but none can be resolved yet.
    """


class NoBodyResolver(Exception):
    """A body position was needed but the simulation was given no resolver.

    Every body lives in the universe artifact (Sol included, since Sprint 044), so
    a :class:`~hvsim.des.Simulation` that holds at a body needs one.
    """


def _resolve(segment: Any, when: datetime, resolve_body: BodyResolver | None) -> Vec3:
    """Resolve the position of the body a segment holds at, in its system's frame."""
    assert segment.body is not None
    if resolve_body is None or segment.system is None:
        raise NoBodyResolver(f"no resolver for {segment.system}/{segment.body}")
    return resolve_body(segment.system, segment.body, when)


def segment_end(segment: Any, when: datetime) -> datetime:
    """Resolve a segment's end instant.

    Closed segments return their fixed ``t_end``. An open-ended segment
    (``t_end is None``) is where a stateful resolver would fix the boundary at
    arrival; until Phase 2c there is none, so it raises.
    """
    if segment.t_end is not None:
        return segment.t_end
    raise OpenEndedSegment(segment.kind)


def evaluate(
    segment: Any, when: datetime, resolve_body: BodyResolver | None = None
) -> tuple[Vec3, Vec3, Phase]:
    """Return ``(position, velocity, phase)`` for an active segment at ``when``.

    Positions are in the segment's frame: heliocentric (per ``system``) for
    ``transit``/``layover``/``wormhole_transit`` arrival, galactic for
    ``hyper_cruise``.
    """
    if segment.kind == "transit":
        assert segment.trajectory is not None
        st = segment.trajectory.state((when - segment.t_start).total_seconds())
        return st.position, st.velocity, "transit"
    if segment.kind == "layover":
        return _resolve(segment, when, resolve_body), ZERO, "layover"
    if segment.kind == "hyper_cruise":
        # Accel/coast/decel in the galactic frame (apparent units). Same closed-form
        # trajectory as a transit, just reported in the galactic frame.
        assert segment.trajectory is not None
        st = segment.trajectory.state((when - segment.t_start).total_seconds())
        return st.position, st.velocity, "hyper_cruise"
    if segment.kind == "wormhole_queue":
        # Holding at the nexus in the origin system, waiting for a transit slot.
        # The ship ran out to the nexus (Sprint 037), so it holds there in the
        # from_system frame; ``nexus_pos`` is None only for a non-host-originating
        # leg whose queue point isn't modelled yet — then fall back to the star
        # centre. The queue position is read separately via :func:`queue_position`.
        return (segment.nexus_pos or ZERO), ZERO, "queued"
    if segment.kind == "wormhole_transit":
        # Near-instant translation; reported at the destination star centre
        # (origin of the to_system frame). Position precision is immaterial.
        return ZERO, ZERO, "wormhole_transit"
    raise UnknownSegmentKind(segment.kind)


def queue_position(segment: Any, when: datetime) -> int | None:
    """Queue position (1 == next to transit) of a resolved ``wormhole_queue`` segment.

    ``#N`` = (transit-opens still ahead at ``when``) + 1; counts down to the pop.
    Returns None for any other kind or before the resolver has run.
    """
    if segment.kind != "wormhole_queue" or segment.queue_ahead is None:
        return None
    return sum(1 for t in segment.queue_ahead if t > when) + 1
