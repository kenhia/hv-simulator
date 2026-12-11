"""SQLAlchemy models and engine setup (SQLite).

One table: ``routes``, the filed galaxy routes. Each row stores the filed
document verbatim and is recompiled against the universe artifact on read.

The Phase 1 tables (``ships``, ``flight_plans``, ``waypoints``, ``segments``) were
removed in Sprint 044. A database created before then still holds them, empty;
nothing reads them and nothing drops them.
"""

from __future__ import annotations

import logging
import uuid
from datetime import datetime

from sqlalchemy import DateTime, Index, String, create_engine, text
from sqlalchemy.engine import Engine
from sqlalchemy.orm import DeclarativeBase, Mapped, mapped_column, sessionmaker


class Base(DeclarativeBase):
    pass


def _new_id() -> str:
    return uuid.uuid4().hex


class RouteRow(Base):
    """A filed multi-mode galaxy route, addressed by ship transponder.

    Stores the filed-route JSON verbatim; state queries recompile it against the
    universe artifact (deterministic), so no per-segment rows are needed.

    ``status`` is ``active`` (the ship's current route), ``superseded`` (replaced by
    a later filing) or ``aborted``. An arrived one-shot route **stays active**: it is
    the ship's record of where it is (the board shows it ``arrived``, the planner
    pre-fills its origin from it) until the next filing supersedes it. So the active
    set is bounded by the number of ships. (The schema used to declare a
    ``complete`` status that nothing wrote; the event-model engine replaces this
    lifecycle, spec §9.)

    At most one route per transponder is active: a partial unique index enforces
    it, so two concurrent filings cannot both land (Sprint 044, E5).
    """

    __tablename__ = "routes"
    __table_args__ = (
        Index(
            "uq_routes_active_transponder",
            "transponder",
            unique=True,
            sqlite_where=text("status = 'active'"),
        ),
    )

    id: Mapped[str] = mapped_column(String, primary_key=True, default=_new_id)
    transponder: Mapped[str] = mapped_column(String, index=True)  # ship identity
    status: Mapped[str] = mapped_column(String, default="active")  # active|superseded|aborted
    filed_json: Mapped[str] = mapped_column(String)  # the filed-route document
    depart_at: Mapped[datetime] = mapped_column(DateTime)
    created_at: Mapped[datetime] = mapped_column(DateTime)


def make_engine(database_url: str) -> Engine:
    """Create an engine; for SQLite, allow cross-thread use (uvicorn workers)."""
    connect_args = {"check_same_thread": False} if database_url.startswith("sqlite") else {}
    return create_engine(database_url, connect_args=connect_args)


log = logging.getLogger(__name__)


def init_db(engine: Engine) -> None:
    """Create the tables, and the one-active-route index on a database that predates it.

    ``create_all`` adds an index only when it creates the table, so an existing
    ``routes`` table gets it here. If the old check-then-insert race ever left a
    transponder with two active rows, every one but the newest is marked
    ``superseded`` first -- exactly what a sequential re-file would have done.
    """
    Base.metadata.create_all(engine)
    with engine.begin() as con:
        dups = con.execute(
            text(
                "SELECT id, transponder FROM routes r WHERE status = 'active' AND EXISTS ("
                "SELECT 1 FROM routes n WHERE n.transponder = r.transponder "
                "AND n.status = 'active' AND (n.created_at > r.created_at "
                "OR (n.created_at = r.created_at AND n.id > r.id)))"
            )
        ).all()
        for route_id, transponder in dups:
            log.warning("superseding duplicate active route %s for %s", route_id, transponder)
            con.execute(
                text("UPDATE routes SET status = 'superseded' WHERE id = :id"), {"id": route_id}
            )
        con.execute(
            text(
                "CREATE UNIQUE INDEX IF NOT EXISTS uq_routes_active_transponder "
                "ON routes (transponder) WHERE status = 'active'"
            )
        )


def make_session_factory(engine: Engine) -> sessionmaker:
    return sessionmaker(bind=engine, expire_on_commit=False)
