"""SQLAlchemy models and engine setup (SQLite).

One table: ``routes``, the filed galaxy routes. Each row stores the filed
document verbatim and is recompiled against the universe artifact on read.

The Phase 1 tables (``ships``, ``flight_plans``, ``waypoints``, ``segments``) were
removed in Sprint 044. A database created before then still holds them, empty;
nothing reads them and nothing drops them.
"""

from __future__ import annotations

import uuid
from datetime import datetime

from sqlalchemy import DateTime, String, create_engine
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
    """

    __tablename__ = "routes"

    id: Mapped[str] = mapped_column(String, primary_key=True, default=_new_id)
    transponder: Mapped[str] = mapped_column(String, index=True)  # ship identity
    status: Mapped[str] = mapped_column(String, default="active")  # active|complete|aborted
    filed_json: Mapped[str] = mapped_column(String)  # the filed-route document
    depart_at: Mapped[datetime] = mapped_column(DateTime)
    created_at: Mapped[datetime] = mapped_column(DateTime)


def make_engine(database_url: str) -> Engine:
    """Create an engine; for SQLite, allow cross-thread use (uvicorn workers)."""
    connect_args = {"check_same_thread": False} if database_url.startswith("sqlite") else {}
    return create_engine(database_url, connect_args=connect_args)


def init_db(engine: Engine) -> None:
    Base.metadata.create_all(engine)


def make_session_factory(engine: Engine) -> sessionmaker:
    return sessionmaker(bind=engine, expire_on_commit=False)
