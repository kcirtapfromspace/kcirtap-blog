//! Logs every flight the ADS-B receiver hears and writes the blog's /flights/ section.

mod airframes;
mod feed;
mod log;
mod page;
mod rarity;
mod track;

use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::{Router, routing::get};
use rarity::Stats;
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use track::Tracker;

const POLL: Duration = Duration::from_secs(5);
/// How long a rendered index and the blog's shell are reused.
const CACHE: Duration = Duration::from_secs(30);

struct App {
    stats: RwLock<Stats>,
    db: Mutex<Connection>,
    /// When the receiver last sent something new, and when the collector last went round.
    heard: AtomicI64,
    beat: AtomicI64,
    stop: AtomicBool,
    index: Mutex<Option<(Instant, Arc<page::Page>)>>,
    shell: Mutex<Option<(Instant, Arc<String>)>>,
    agent: ureq::Agent,
}

fn setting(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.into())
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn agent(timeout: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout)))
        .build()
        .into()
}

fn data_dir() -> PathBuf {
    setting("DATA_DIR", "/data").into()
}

fn refresh_lists(db: &mut Connection, now: i64) -> anyhow::Result<()> {
    let airlines = setting(
        "AIRLINES_URL",
        "http://readsb.adsb-tracker.svc.cluster.local:8080/db/operators.json",
    );
    airframes::refresh(db, &agent(180), &airlines, now)
}

fn main() -> anyhow::Result<()> {
    if let Some(dir) = std::env::args().skip_while(|arg| arg != "replay").nth(1) {
        return replay(dir.into());
    }
    let mut db = log::open(&data_dir())?;
    let app = Arc::new(App {
        stats: RwLock::new(log::stats(&db)?),
        db: Mutex::new(log::open(&data_dir())?),
        heard: AtomicI64::new(now()),
        beat: AtomicI64::new(now()),
        stop: AtomicBool::new(false),
        index: Mutex::default(),
        shell: Mutex::default(),
        agent: agent(4),
    });
    let collector = std::thread::spawn({
        let app = app.clone();
        move || collect(&app, &mut db)
    });
    serve(app.clone())?;
    app.stop.store(true, Relaxed);
    collector.join().expect("collector thread")
}

/// Polls the receiver until told to stop.
fn collect(app: &App, db: &mut Connection) -> anyhow::Result<()> {
    let url = setting(
        "FEED_URL",
        "http://readsb.adsb-tracker.svc.cluster.local:8080/data/aircraft.pb",
    );
    let mut tracker = Tracker::default();
    let (mut last, mut next_chores, mut failing) = (0, 0, false);
    while !app.stop.load(Relaxed) {
        let started = Instant::now();
        app.beat.store(now(), Relaxed);
        if now() >= next_chores {
            next_chores = now() + 3600;
            log::forget_old(db, now())?;
            page::thin(db, &app.stats.read().unwrap(), now())?;
            if airframes::stale(db, now())? {
                if let Err(error) = refresh_lists(db, now()) {
                    println!("airframe lists not refreshed: {error:#}");
                }
                *app.stats.write().unwrap() = log::stats(db)?;
            }
        }
        // Without the lists nothing can be identified, and flights are identified only once.
        if app.stats.read().unwrap().fleet_total == 0 {
            next_chores = now() + 60;
        } else {
            match feed::fetch(&app.agent, &url) {
                Ok(update) if update.now > last => {
                    last = update.now;
                    app.heard.store(last as i64, Relaxed);
                    for trail in tracker.ingest(&update) {
                        log::record(db, &mut app.stats.write().unwrap(), trail)?;
                    }
                    if std::mem::take(&mut failing) {
                        println!("receiver is back");
                    }
                }
                Ok(_) => {}
                Err(error) if !failing => {
                    failing = true;
                    println!("receiver unavailable: {error:#}");
                }
                Err(_) => {}
            }
        }
        std::thread::sleep(POLL.saturating_sub(started.elapsed()));
    }
    for trail in tracker.drain() {
        log::record(db, &mut app.stats.write().unwrap(), trail)?;
    }
    Ok(())
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn serve(app: Arc<App>) -> anyhow::Result<()> {
    let routes = Router::new()
        .route("/flights/", get(|State(app)| respond(app, None)))
        .route("/flights/{id}/", get(|State(app), Path(id): Path<String>| respond(app, Some(id))))
        .route("/flights/{id}", get(|Path(id): Path<i64>| async move {
            Redirect::permanent(&format!("/flights/{id}/"))
        }))
        .route("/healthz", get(|State(app): State<Arc<App>>| async move {
            match now() - app.beat.load(Relaxed) < 600 {
                true => (StatusCode::OK, "ok"),
                false => (StatusCode::INTERNAL_SERVER_ERROR, "collector stopped"),
            }
        }))
        .with_state(app);
    let listener = tokio::net::TcpListener::bind(setting("LISTEN", "0.0.0.0:8080")).await?;
    println!("listening on {}", listener.local_addr()?);
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    axum::serve(listener, routes)
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
        })
        .await?;
    Ok(())
}

async fn respond(app: Arc<App>, id: Option<String>) -> Response {
    let rendered = tokio::task::spawn_blocking(move || render(&app, id)).await;
    match rendered.map_err(anyhow::Error::from).flatten() {
        Ok((status, html)) => {
            let headers = [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::CACHE_CONTROL, "public, max-age=60"),
            ];
            (status, headers, html).into_response()
        }
        // nginx turns this into the blog's own "log is offline" page.
        Err(error) => {
            println!("page failed: {error:#}");
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
    }
}

fn render(app: &App, id: Option<String>) -> anyhow::Result<(StatusCode, String)> {
    let shell = shell(app)?;
    let (status, page) = match id {
        None => (StatusCode::OK, index(app)?),
        Some(id) => {
            let db = app.db.lock().unwrap();
            let stats = app.stats.read().unwrap();
            match id.parse().ok().map(|id| page::flight(&db, &stats, id)).transpose()?.flatten() {
                Some(page) => (StatusCode::OK, Arc::new(page)),
                None => (StatusCode::NOT_FOUND, Arc::new(page::missing())),
            }
        }
    };
    let html = page::fill(&shell, &page).ok_or_else(|| anyhow::anyhow!("the shell has no slot"))?;
    Ok((status, html))
}

fn index(app: &App) -> anyhow::Result<Arc<page::Page>> {
    let mut cached = app.index.lock().unwrap();
    if let Some((at, page)) = &*cached
        && at.elapsed() < CACHE
    {
        return Ok(page.clone());
    }
    let heard = app.heard.load(Relaxed);
    let quiet_since = (now() - heard > 900).then_some(heard);
    let page = page::index(&app.db.lock().unwrap(), &app.stats.read().unwrap(), quiet_since)?;
    let page = Arc::new(page);
    *cached = Some((Instant::now(), page.clone()));
    Ok(page)
}

/// The blog's own page, so header, styles and menu always match the site. An old copy is better
/// than none while the blog restarts.
fn shell(app: &App) -> anyhow::Result<Arc<String>> {
    let mut cached = app.shell.lock().unwrap();
    if let Some((at, html)) = &*cached
        && at.elapsed() < CACHE
    {
        return Ok(html.clone());
    }
    let url =
        setting("SHELL_URL", "http://kcirtap-site.kcirtap.svc.cluster.local/flights/index.html");
    let fetched = app.agent.get(&url).call().and_then(|mut r| r.body_mut().read_to_string());
    let html = match (fetched, &*cached) {
        (Ok(html), _) => Arc::new(html),
        (Err(_), Some((_, old))) => old.clone(),
        (Err(error), None) => return Err(error.into()),
    };
    *cached = Some((Instant::now(), html.clone()));
    Ok(html)
}

/// Runs recorded `aircraft.pb` files through the log and prints what would be kept.
fn replay(dir: PathBuf) -> anyhow::Result<()> {
    let mut db = log::open(&data_dir())?;
    if airframes::stale(&db, now())? {
        refresh_lists(&mut db, now())?;
    }
    let mut stats = log::stats(&db)?;
    let mut updates = vec![];
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "pb") {
            updates.push(<feed::Update as prost::Message>::decode(&std::fs::read(path)?[..])?);
        }
    }
    updates.sort_by_key(|update| update.now);
    let mut tracker = Tracker::default();
    let mut flights = vec![];
    let mut trails: Vec<_> = updates.iter().flat_map(|update| tracker.ingest(update)).collect();
    trails.extend(tracker.drain());
    for trail in trails {
        flights.extend(log::record(&db, &mut stats, trail)?);
    }
    let mut scored: Vec<_> = flights.iter().map(|f| (stats.score(f), f)).collect();
    scored.sort_by(|a, b| b.0.0.total_cmp(&a.0.0));
    println!("{} snapshots, {} flights", updates.len(), flights.len());
    for ((score, reasons), f) in scored.iter().take(40) {
        let why: Vec<_> = reasons.iter().map(|r| format!("{:.1} {}", r.bits, r.text)).collect();
        println!("{score:5.1}  {:8} {:5} {:28} {}", f.callsign, f.icao_type, f.name, why.join(" | "));
    }
    Ok(())
}
