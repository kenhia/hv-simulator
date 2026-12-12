//! The axum router: the contract's endpoints, the feed, the dev knobs, the UI.
//!
//! Handlers hold the simulation's lock (a std mutex the drain thread also
//! takes), so each runs on the blocking pool rather than a reactor thread.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::Stream;
use hv_core::id::{JunctionId, SystemId, Transponder};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::api::{ClockUpdate, FiledRouteIn, PlanRequest};
use crate::dev::{PhantomScaleRequest, SyntheticRequest, UiMetricsIn};
use crate::engine::{ApiError, ApiResult, Engine};
use crate::feed::{self, Encoded, FeedHub, FeedMessage};

type Shared = Arc<Engine>;

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status =
            StatusCode::from_u16(self.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (status, Json(serde_json::json!({"detail": self.detail()}))).into_response()
    }
}

/// Run `f` against the engine on the blocking pool.
async fn blocking<T, F>(e: Shared, f: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&Engine) -> ApiResult<T> + Send + 'static,
{
    tokio::task::spawn_blocking(move || f(&e))
        .await
        .map_err(|err| ApiError::Internal(err.to_string()))?
}

fn ok<T: Serialize>(v: T) -> ApiResult<Json<T>> {
    Ok(Json(v))
}

#[derive(Debug, Default, Deserialize)]
struct At {
    at: Option<String>,
}

/// The whole router. `ui` is the built SPA, served at `/ui` when present.
pub fn router(engine: Shared, ui: Option<PathBuf>) -> Router {
    let mut r = Router::new()
        .route("/", get(|| async { Redirect::temporary("/ui/") }))
        .route(
            "/health",
            get(|State(e): State<Shared>| async move { blocking(e, |e| ok(e.health())).await }),
        )
        .route(
            "/systems",
            get(|State(e): State<Shared>| async move { blocking(e, |e| ok(e.systems())).await }),
        )
        .route(
            "/systems/{id}",
            get(
                |State(e): State<Shared>, Path(id): Path<SystemId>, Query(q): Query<At>| async move {
                    blocking(e, move |e| ok(e.system_detail(&id, q.at.as_deref())?)).await
                },
            ),
        )
        .route(
            "/systems/{id}/places",
            get(
                |State(e): State<Shared>, Path(id): Path<SystemId>, Query(q): Query<At>| async move {
                    blocking(e, move |e| ok(e.places(&id, q.at.as_deref())?)).await
                },
            ),
        )
        .route(
            "/systems/{id}/bodies",
            get(
                |State(e): State<Shared>, Path(id): Path<SystemId>, Query(q): Query<At>| async move {
                    blocking(e, move |e| ok(e.bodies(&id, q.at.as_deref())?)).await
                },
            ),
        )
        .route(
            "/systems/{a}/distance/{b}",
            get(
                |State(e): State<Shared>, Path((a, b)): Path<(SystemId, SystemId)>| async move {
                    blocking(e, move |e| ok(e.distance(&a, &b))).await
                },
            ),
        )
        .route(
            "/junctions",
            get(|State(e): State<Shared>| async move { blocking(e, |e| ok(e.junctions())).await }),
        )
        .route(
            "/junctions/{id}/queue",
            get(
                |State(e): State<Shared>, Path(id): Path<JunctionId>, Query(q): Query<At>| async move {
                    blocking(e, move |e| ok(e.junction_queue(&id, q.at.as_deref())?)).await
                },
            ),
        )
        .route(
            "/junctions/{id}/orders",
            post(|Path(_id): Path<String>| async {
                ApiError::NotImplemented(
                    "junction orders (pause, resume, clear, posture) are reserved (spec §7.3)"
                        .into(),
                )
            }),
        )
        .route(
            "/nations",
            get(|State(e): State<Shared>| async move { blocking(e, |e| ok(e.nations())).await }),
        )
        .route(
            "/wormholes",
            get(|State(e): State<Shared>| async move { blocking(e, |e| ok(e.wormholes())).await }),
        )
        .route(
            "/plan",
            post(
                |State(e): State<Shared>, Json(body): Json<PlanRequest>| async move {
                    blocking(e, move |e| ok(e.plan(&body)?)).await
                },
            ),
        )
        .route(
            "/fleet",
            get(|State(e): State<Shared>, Query(q): Query<At>| async move {
                blocking(e, move |e| ok(e.fleet(q.at.as_deref())?)).await
            }),
        )
        .route(
            "/fleet/ships",
            get(|State(e): State<Shared>| async move {
                blocking(e, |e| ok(e.ships_catalog())).await
            }),
        )
        .route(
            "/fleet/routes",
            post(
                |State(e): State<Shared>, Json(body): Json<FiledRouteIn>| async move {
                    blocking(e, move |e| e.file_route(&body))
                        .await
                        .map(|r| (StatusCode::CREATED, Json(r)))
                },
            ),
        )
        .route(
            "/fleet/{tp}/state",
            get(
                |State(e): State<Shared>, Path(tp): Path<Transponder>, Query(q): Query<At>| async move {
                    blocking(e, move |e| ok(e.ship_state(&tp, q.at.as_deref())?)).await
                },
            ),
        )
        .route(
            "/fleet/{tp}/route",
            get(|State(e): State<Shared>, Path(tp): Path<Transponder>| async move {
                blocking(e, move |e| ok(e.ship_route(&tp)?)).await
            })
            .delete(|State(e): State<Shared>, Path(tp): Path<Transponder>| async move {
                blocking(e, move |e| ok(e.abort_route(&tp)?)).await
            }),
        )
        .route(
            "/fleet/{tp}/priority",
            post(|Path(_tp): Path<String>| async {
                ApiError::NotImplemented("priority claims are reserved (spec §7.2)".into())
            }),
        )
        .route(
            "/clock",
            get(|State(e): State<Shared>| async move { blocking(e, |e| ok(e.clock())).await }).put(
                |State(e): State<Shared>, Json(body): Json<ClockUpdate>| async move {
                    blocking(e, move |e| ok(e.set_clock(&body)?)).await
                },
            ),
        )
        .route("/metrics", get(metrics))
        .route("/feed", get(feed_sse))
        .route(
            "/dev/phantom-scale",
            post(
                |State(e): State<Shared>, Json(body): Json<PhantomScaleRequest>| async move {
                    blocking(e, move |e| ok(e.set_phantom_scale(body.factor)?)).await
                },
            ),
        )
        .route(
            "/dev/ui-metrics",
            post(
                |State(e): State<Shared>, Json(body): Json<UiMetricsIn>| async move {
                    blocking(e, move |e| ok(e.record_ui_metrics(&body)?)).await
                },
            ),
        )
        .route(
            "/dev/synthetic",
            post(
                |State(e): State<Shared>, Json(body): Json<SyntheticRequest>| async move {
                    blocking(e, move |e| ok(e.add_synthetic(&body)?)).await
                },
            )
            .delete(|State(e): State<Shared>| async move {
                blocking(e, |e| ok(e.remove_synthetic()?)).await
            }),
        );
    if let Some(dir) = ui {
        let index = dir.join("index.html");
        r = r.nest_service(
            "/ui",
            tower_http::services::ServeDir::new(dir)
                .append_index_html_on_directories(true)
                .fallback(tower_http::services::ServeFile::new(index)),
        );
    }
    r.with_state(engine)
}

async fn metrics(State(e): State<Shared>) -> Response {
    match tokio::task::spawn_blocking(move || crate::metrics::render(&e)).await {
        Ok(body) => (
            [(
                header::CONTENT_TYPE,
                "text/plain; version=0.0.4; charset=utf-8",
            )],
            body,
        )
            .into_response(),
        Err(err) => ApiError::Internal(err.to_string()).into_response(),
    }
}

/// Counts a connected feed client for as long as its stream lives.
struct Subscriber(Arc<FeedHub>);

impl Subscriber {
    fn new(hub: &Arc<FeedHub>) -> Self {
        hub.subscribers.fetch_add(1, Ordering::Relaxed);
        Self(Arc::clone(hub))
    }
}

impl Drop for Subscriber {
    fn drop(&mut self) {
        self.0.subscribers.fetch_sub(1, Ordering::Relaxed);
    }
}

fn event_of(hub: &FeedHub, m: &Encoded) -> Event {
    hub.messages.fetch_add(1, Ordering::Relaxed);
    hub.bytes.fetch_add(m.wire_len() as u64, Ordering::Relaxed);
    let ev = Event::default().event(m.event).data(&*m.data);
    match m.id {
        Some(id) => ev.id(id.to_string()),
        None => ev,
    }
}

/// `GET /feed` (§10.2–§10.3). Subscribes and builds the snapshot under the
/// simulation's lock — the drain publishes under that lock too — so the first
/// message after the snapshot is exactly the next applied event. A
/// `Last-Event-ID` still inside the ring resumes instead of re-snapshotting.
async fn feed_sse(
    State(e): State<Shared>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    let last: Option<u64> = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse().ok());
    let hub = Arc::clone(&e.feed);
    let (rx, first) = tokio::task::spawn_blocking(move || {
        let sim = e.lock();
        let rx = e.feed.subscribe();
        let head = sim.world().last_log_seq();
        let first: VecDeque<Arc<Encoded>> = match last.and_then(|l| e.feed.since(l, head)) {
            Some(missed) => missed.into(),
            None => {
                let snap = feed::snapshot(&sim, sim.now((e.wall)()));
                let seq = snap.log_seq;
                VecDeque::from([Arc::new(Encoded::new(
                    &FeedMessage::Snapshot(snap),
                    seq,
                    true,
                ))])
            }
        };
        (rx, first)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))?;

    struct St {
        first: VecDeque<Arc<Encoded>>,
        rx: broadcast::Receiver<Arc<Encoded>>,
        stop: tokio::sync::watch::Receiver<bool>,
        hub: Arc<FeedHub>,
        _sub: Subscriber,
    }
    let st = St {
        first,
        rx,
        stop: hub.stopping(),
        _sub: Subscriber::new(&hub),
        hub,
    };
    let stream = futures_util::stream::unfold(st, |mut st| async move {
        if *st.stop.borrow() {
            return None;
        }
        if let Some(m) = st.first.pop_front() {
            let ev = event_of(&st.hub, &m);
            return Some((Ok(ev), st));
        }
        tokio::select! {
            r = st.rx.recv() => match r {
                Ok(m) => {
                    let ev = event_of(&st.hub, &m);
                    Some((Ok(ev), st))
                }
                // Too slow to keep up: end the stream. The client reconnects with
                // Last-Event-ID and is resumed or re-snapshotted.
                Err(_) => None,
            },
            // The engine is stopping (FeedHub::close): end the stream so the
            // graceful shutdown is not held open by a connected browser.
            _ = st.stop.changed() => None,
        }
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}
