"""flightplan — the ship's performance envelope (:class:`Ship`).

The Phase 1 Sol-only plan compiler that lived here was removed in Sprint 044:
every route, in-system or interstellar, compiles through :mod:`hvsim.route`
against the universe artifact (Sol included).
"""

from .ship import Ship

__all__ = ["Ship"]
