"""des — the lazy, deterministic discrete-event simulation core.

The engine's execution substrate (Phase 2b re-founding). Filed segments become
boundary **events**; ``state(T)`` replays events up to ``T`` then evaluates the
active segment analytically — preserving Phase 1's zero-drift, no-loop, fully
reproducible behaviour while structurally admitting the resolver-fixed,
open-ended boundaries the Phase 2c wormhole queue needs.

The math libraries (``kinematics``, the artifact's orbit math) are unchanged inputs; this
package owns only the event model and the replay.
"""

from .core import ShipState, Simulation
from .event import Event, EventQueue
from .model import (
    SEGMENT_KINDS,
    BodyResolver,
    Frame,
    NoBodyResolver,
    OpenEndedSegment,
    Phase,
    SegmentKind,
    UnknownSegmentKind,
    evaluate,
    segment_end,
)
from .segment import Segment

__all__ = [
    "SEGMENT_KINDS",
    "BodyResolver",
    "Frame",
    "Event",
    "EventQueue",
    "OpenEndedSegment",
    "Phase",
    "Segment",
    "SegmentKind",
    "ShipState",
    "Simulation",
    "UnknownSegmentKind",
    "NoBodyResolver",
    "evaluate",
    "segment_end",
]
