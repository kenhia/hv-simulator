"""The discrete-event core: parity with the analytic oracle, determinism, the model.

The headline guarantee of the Sprint 013 re-founding is **zero-drift parity**:
executing the canonical Earth -> Titan Station -> Earth run on the DES core
reproduces the original analytic linear scan exactly. The oracle below is that
*frozen pre-DES algorithm* kept here so the parity claim is independent of the
production code path. Since Sprint 044 the run compiles through the route compiler
against the real artifact (Sol is an artifact system), and both paths resolve body
positions through the same artifact resolver.

Tolerance: positions/velocities are compared at abs=1e-6 m -- both paths perform
the *identical* float operations, so they agree to the bit; the epsilon only
guards against incidental reordering. Phase, segment, and ETA must match exactly.
"""

from __future__ import annotations

from datetime import UTC, datetime, timedelta

import pytest

from hvsim.clock import PD_ANCHOR, T_YEAR, SimClock
from hvsim.des import (
    Event,
    EventQueue,
    OpenEndedSegment,
    Segment,
    ShipState,
    Simulation,
    UnknownSegmentKind,
    evaluate,
    segment_end,
)
from hvsim.flightplan import Ship
from hvsim.kinematics import ZERO, Vec3
from hvsim.route import CompiledRoute, Route, RouteLeg, compile_route, simulation_for_route
from hvsim.universe import Universe, resolve_position

DEPART = datetime(2026, 1, 1, tzinfo=UTC)
MERCHANT = Ship(name="SS Test Merchant", max_accel_g=250.0, max_velocity_c=0.6)


def _canonical(u: Universe) -> CompiledRoute:
    route = Route(
        MERCHANT,
        "sol",
        "earth",
        [
            RouteLeg("nspace", "sol", "titan-station", timedelta(hours=6)),
            RouteLeg("nspace", "sol", "earth"),
        ],
        DEPART,
    )
    return compile_route(route, u)


@pytest.fixture
def compiled(real_universe: Universe) -> CompiledRoute:
    return _canonical(real_universe)


@pytest.fixture
def sim(compiled: CompiledRoute, real_universe: Universe) -> Simulation:
    return simulation_for_route(compiled, real_universe)


def _oracle_state(u: Universe, compiled: CompiledRoute, when: datetime) -> ShipState:
    """The pre-DES analytic algorithm, frozen as the parity oracle."""
    route = compiled.route
    segments = compiled.segments

    def pos(body: str) -> Vec3:
        p = resolve_position(u, "sol", body, when)
        assert p is not None
        return p

    if not segments or when < route.depart_at:
        return ShipState(
            when, pos(route.origin_body), ZERO, "predeparture", None, route.depart_at, "sol"
        )

    for seg in segments:
        assert seg.t_end is not None
        if seg.t_start <= when < seg.t_end:
            if seg.kind == "transit":
                assert seg.trajectory is not None
                st = seg.trajectory.state((when - seg.t_start).total_seconds())
                return ShipState(when, st.position, st.velocity, "transit", seg.seq, seg.t_end)
            assert seg.body is not None
            return ShipState(when, pos(seg.body), ZERO, "layover", seg.seq, seg.t_end)

    assert compiled.final_body is not None
    return ShipState(when, pos(compiled.final_body), ZERO, "arrived", None, None)


def _assert_states_match(a: ShipState, b: ShipState) -> None:
    assert a.phase == b.phase
    assert a.segment_seq == b.segment_seq
    assert a.eta == b.eta
    assert a.when == b.when
    assert a.position == pytest.approx(b.position, abs=1e-6)
    assert a.velocity == pytest.approx(b.velocity, abs=1e-6)


# --- Parity: DES state(T) == the frozen analytic oracle -------------------------


def test_des_matches_analytic_oracle_across_dense_sweep(sim, compiled, real_universe) -> None:

    span = (compiled.arrival + timedelta(hours=2)) - (DEPART - timedelta(hours=2))
    steps = 300
    for i in range(steps + 1):
        when = DEPART - timedelta(hours=2) + (span * i / steps)
        _assert_states_match(sim.state(when), _oracle_state(real_universe, compiled, when))


def test_des_matches_oracle_exactly_at_boundaries(sim, compiled, real_universe) -> None:
    eps = timedelta(microseconds=1)
    instants = [DEPART]
    for seg in compiled.segments:
        assert seg.t_end is not None
        instants += [seg.t_start, seg.t_start + eps, seg.t_end - eps, seg.t_end]
    for when in instants:
        _assert_states_match(sim.state(when), _oracle_state(real_universe, compiled, when))


# --- Determinism ----------------------------------------------------------------


def test_state_is_deterministic(sim, real_universe) -> None:
    sim_a = sim
    sim_b = simulation_for_route(_canonical(real_universe), real_universe)
    for hours in (0, 3, 6, 12, 24, 36):
        when = DEPART + timedelta(hours=hours)
        assert sim_a.state(when) == sim_b.state(when)  # identical, field-for-field


def test_replay_independent_of_query_order(sim) -> None:
    # Querying forwards, backwards, or shuffled yields the same per-instant state.
    times = [DEPART + timedelta(hours=h) for h in range(0, 40, 2)]
    forward = {t: sim.state(t) for t in times}
    for t in reversed(times):
        assert sim.state(t) == forward[t]


# --- Event queue ----------------------------------------------------------------


def test_event_queue_pops_in_time_then_order() -> None:
    q = EventQueue()
    t0 = DEPART
    # Push out of order, including a tie at t0 broken by `order`.
    q.push(Event(t0 + timedelta(hours=1), 5, "enter"))
    q.push(Event(t0, 2, "enter"))
    q.push(Event(t0, 1, "enter"))
    popped = [(e.t, e.order) for e in (q.pop(), q.pop(), q.pop())]
    assert popped == [(t0, 1), (t0, 2), (t0 + timedelta(hours=1), 5)]
    assert not q


def test_advance_to_is_lazy_and_picks_active_segment(sim, compiled) -> None:
    assert sim.advance_to(DEPART - timedelta(hours=1)) is None  # nothing entered
    first = sim.advance_to(DEPART)
    assert first is not None and first.seq == 0
    layover = compiled.segments[1]
    mid = sim.advance_to(layover.t_start + timedelta(hours=1))
    assert mid is not None and mid.seq == 1
    last = sim.advance_to(compiled.arrival - timedelta(seconds=1))
    assert last is not None and last.seq == 2


# --- The segment model: exhaustive dispatch + the resolver seam -----------------


def test_evaluate_rejects_unknown_kind() -> None:
    bogus = Segment(seq=0, kind="warp", t_start=DEPART, t_end=DEPART + timedelta(hours=1))
    with pytest.raises(UnknownSegmentKind):
        evaluate(bogus, DEPART)


def test_segment_end_resolves_closed_and_rejects_open_ended() -> None:
    closed = Segment(seq=0, kind="layover", t_start=DEPART, t_end=DEPART + timedelta(hours=6))
    assert segment_end(closed, DEPART) == closed.t_end
    # An open-ended boundary (t_end=None) is the Phase 2c wormhole-queue seam:
    # the model admits it, but no resolver can fix it yet.
    open_ended = Segment(seq=1, kind="layover", t_start=DEPART, t_end=None)
    with pytest.raises(OpenEndedSegment):
        segment_end(open_ended, DEPART)


# --- PD calendar ----------------------------------------------------------------


def test_pd_anchor_reads_1905() -> None:
    # 2026-01-01 = 1905 PD (Ken, 2026-12-11, korg #5347; 1890 PD before Sprint 053).
    clock = SimClock()
    assert clock.to_pd(PD_ANCHOR) == pytest.approx(1905.0)


def test_pd_calendar_survives_restart_and_jump() -> None:
    # Regression (Sprint 044, E7): the PD date was anchored to process start, so
    # every restart -- and every dev jump -- read the epoch year again.
    when = PD_ANCHOR + 3 * T_YEAR
    a = SimClock(sim_epoch=when)
    b = SimClock(sim_epoch=when + timedelta(days=40))
    b.jump_to(when)
    assert a.pd_now() == pytest.approx(1908.0, abs=1e-6)
    assert b.to_pd(when) == a.to_pd(when) == pytest.approx(1908.0)


def test_pd_year_advances_one_per_terran_year() -> None:
    clock = SimClock()
    assert clock.to_pd(PD_ANCHOR + T_YEAR) == pytest.approx(1906.0)
    assert clock.to_pd(PD_ANCHOR + 10 * T_YEAR) == pytest.approx(1915.0)


def test_pd_round_trips() -> None:
    clock = SimClock()
    for pd in (1905.0, 1900.5, 1851.25, 2003.75):
        assert clock.to_pd(clock.from_pd(pd)) == pytest.approx(pd)


def test_pd_epoch_year_is_configurable() -> None:
    clock = SimClock(pd_epoch_year=1900.0)
    assert clock.to_pd(PD_ANCHOR) == pytest.approx(1900.0)
