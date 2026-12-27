//! The HTML the service writes into the blog's own page.

use crate::log::{self, Flight, KEEP_BITS};
use crate::rarity::{Reason, Stats, thousands};
use crate::track::{Point, distance_nm, flatten};
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// The receiver as the public radar page already gives it, to about half a mile.
const RECEIVER: (f64, f64) = (39.77, -105.02);
const DAYS: usize = 14;
const PER_DAY: usize = 6;
const BEST: usize = 6;

/// What the blog's template calls the page. Flight pages put their own title here.
const TITLE: &str = "Rare flights over Denver";
const URL: &str = "https://kcirtap.io/flights/";
const SLOT: (&str, &str) = ("<flight-log>", "</flight-log>");

pub struct Page {
    pub title: String,
    pub path: String,
    pub body: String,
}

/// Puts a page into the blog's shell, or `None` when the shell has no slot for it.
pub fn fill(shell: &str, page: &Page) -> Option<String> {
    let (before, rest) = shell.split_once(SLOT.0)?;
    let (_, after) = rest.split_once(SLOT.1)?;
    let retitle = |html: &str| {
        html.replace(TITLE, &escape(&page.title)).replace(URL, &format!("{URL}{}", page.path))
    };
    Some([&retitle(before), SLOT.0, &page.body, SLOT.1, &retitle(after)].concat())
}

struct Scored {
    flight: Flight,
    score: f64,
    reasons: Vec<Reason>,
    day: Date,
}

fn local(t: i64) -> jiff::Zoned {
    let denver = TimeZone::get("America/Denver").expect("bundled time zones");
    Timestamp::from_second(t).unwrap_or_default().to_zoned(denver)
}

/// The best flights of each recent day, and the best overall. An aircraft appears once in each
/// list, with its best flight.
fn choose(mut flights: Vec<Scored>) -> (Vec<Scored>, Vec<Vec<usize>>, Vec<usize>) {
    flights.retain(|f| f.score >= KEEP_BITS);
    flights.sort_by(|a, b| b.score.total_cmp(&a.score));

    let mut seen = HashSet::new();
    let best = (0..flights.len()).filter(|&i| seen.insert(flights[i].flight.addr)).take(BEST).collect();

    let mut dates: Vec<Date> = flights.iter().map(|f| f.day).collect();
    dates.sort_unstable_by(|a, b| b.cmp(a));
    dates.dedup();
    dates.truncate(DAYS);
    let mut days = vec![vec![]; dates.len()];
    seen.clear();
    for (i, f) in flights.iter().enumerate() {
        if let Some(day) = dates.iter().position(|d| *d == f.day)
            && seen.insert(f.flight.addr)
            && days[day].len() < PER_DAY
        {
            days[day].push(i);
        }
    }
    days.retain(|day| !day.is_empty());
    (flights, days, best)
}

/// Days that have left the index keep only the flights it last showed, so links to those still
/// work and the log stays small.
pub fn thin(db: &Connection, stats: &Stats, now: i64) -> anyhow::Result<()> {
    let cutoff = local(now).date().saturating_sub(jiff::Span::new().days(DAYS as i64 + 1));
    let mut days: HashMap<Date, Vec<(f64, i64)>> = HashMap::new();
    for flight in log::kept(db)? {
        let day = local(flight.ended).date();
        if day < cutoff {
            days.entry(day).or_default().push((stats.score(&flight).0, flight.id));
        }
    }
    for mut flights in days.into_values() {
        flights.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, id) in flights.iter().skip(PER_DAY) {
            db.execute("UPDATE flight SET trail = NULL WHERE id = ?", [id])?;
        }
    }
    Ok(())
}

pub fn index(db: &Connection, stats: &Stats, quiet_since: Option<i64>) -> anyhow::Result<Page> {
    let scored = log::kept(db)?
        .into_iter()
        .map(|flight| {
            let (score, reasons) = stats.score(&flight);
            Scored { day: local(flight.ended).date(), flight, score, reasons }
        })
        .collect();
    let (flights, days, best) = choose(scored);

    let mut body = String::new();
    let since: Option<i64> = db.query_row("SELECT min(started) FROM flight", [], |r| r.get(0))?;
    if let Some(since) = since {
        write!(
            body,
            "<p class=flights-count>{} flights and {} aircraft types logged since {}.</p>",
            thousands(stats.total),
            thousands(stats.types_seen() as u32),
            local(since).strftime("%-d %B %Y"),
        )?;
    }
    if let Some(since) = quiet_since {
        write!(
            body,
            "<p class=flights-quiet>The receiver has been quiet since {}.</p>",
            local(since).strftime("%-d %B, %H:%M"),
        )?;
    }
    if flights.is_empty() {
        body += "<p>Nothing unusual yet. The log compares each flight with the ones before it, \
                 so the first rare ones show up after a few hours.</p>";
    } else {
        body += LEGEND;
    }
    let mut section = |title: &str, picks: &[usize]| -> anyhow::Result<()> {
        write!(body, "<h2>{title}</h2><ul class=flights>")?;
        for &i in picks {
            card(&mut body, &flights[i], &log::trail(db, flights[i].flight.id)?)?;
        }
        body += "</ul>";
        Ok(())
    };
    // Until a few days have passed this would repeat the lists below it.
    if days.len() > 3 {
        section("Rarest so far", &best)?;
    }
    for day in &days {
        section(&flights[day[0]].day.strftime("%A %-d %B").to_string(), day)?;
    }
    body += HOW;
    Ok(Page { title: TITLE.into(), path: String::new(), body })
}

const LEGEND: &str = "<p class=flights-legend>Altitude \
    <span class=a0>under 10,000 ft</span> <span class=a1>10,000</span> \
    <span class=a2>25,000</span> <span class=a3>40,000 and up</span></p>";

const HOW: &str = "<h2>How flights get here</h2>\
    <p>Nobody picks these. A small service listens to the same receiver as the \
    <a href=/radar/>live radar</a>, logs every flight, and works out how often this antenna has \
    heard the same aircraft type, operator, country of registration, altitude, speed and shape of \
    trail. The least likely flights land here within about ten minutes of going out of range. When \
    something becomes a regular, it drops off by itself.</p>\
    <p>The drawings are the ground tracks as received, north up. Each has its own scale. Aircraft \
    whose owners have asked not to be tracked in public (the FAA's LADD and PIA lists) are counted \
    but never shown.</p>\
    <p>Aircraft details come from <a href=https://github.com/wiedehopf/tar1090-db>tar1090-db</a> \
    and <a href=https://github.com/sdr-enthusiasts/plane-alert-db>plane-alert-db</a>, which is \
    available under the <a href=https://opendatacommons.org/licenses/odbl/1-0/>Open Database \
    License</a>.</p>";

fn title(flight: &Flight) -> String {
    [&flight.name, &flight.icao_type]
        .into_iter()
        .find(|name| !name.is_empty())
        .cloned()
        .unwrap_or_else(|| "Unidentified aircraft".into())
}

fn who(flight: &Flight) -> String {
    let id = if flight.callsign.is_empty() { &flight.reg } else { &flight.callsign };
    let parts = [&flight.operator, id];
    parts.into_iter().filter(|part| !part.is_empty()).cloned().collect::<Vec<_>>().join(" · ")
}

fn card(out: &mut String, item: &Scored, points: &[Point]) -> std::fmt::Result {
    let flight = &item.flight;
    write!(
        out,
        "<li><a href=/flights/{}/>{}<h3>{}</h3><p class=flights-who>{}</p></a><ul class=flights-why>",
        flight.id,
        signature(points),
        escape(&title(flight)),
        escape(&who(flight)),
    )?;
    for reason in item.reasons.iter().take(2) {
        write!(out, "<li>{}</li>", escape(&reason.text))?;
    }
    write!(out, "</ul><time>{}</time></li>", local(flight.started).strftime("%-d %b, %H:%M"))
}

pub fn flight(db: &Connection, stats: &Stats, id: i64) -> anyhow::Result<Option<Page>> {
    let Some(flight) = log::find(db, id)? else { return Ok(None) };
    let points = log::trail(db, id)?;
    let (start, end) = (local(flight.started), local(flight.ended));
    let mut body = String::from("<p><a href=/flights/>← All rare flights</a></p><ul class=flights-why>");
    for reason in stats.score(&flight).1 {
        write!(body, "<li>{}</li>", escape(&reason.text))?;
    }
    write!(
        body,
        "</ul>{LEGEND}<div id=flight-map>{}</div>{}<dl class=flights-facts>",
        signature(&points),
        profile(&points),
    )?;
    let range = points.iter().map(|p| distance_nm(RECEIVER, (p.lat, p.lon)));
    let (near, far) = range.fold((f64::MAX, 0.0f64), |(near, far), d| (near.min(d), far.max(d)));
    for (term, value) in [
        ("Heard", format!("{} to {}", start.strftime("%A %-d %B %Y, %H:%M"), end.strftime("%H:%M %Z"))),
        ("Callsign", flight.callsign.clone()),
        ("Registration", flight.reg.clone()),
        ("Type code", flight.icao_type.clone()),
        ("Operator", flight.operator.clone()),
        ("Registered in", flight.country.clone()),
        ("Highest", format!("{} ft", thousands(flight.shape.max_alt.max(0) as u32))),
        ("Fastest", format!("{} kt over the ground", flight.shape.max_gs)),
        ("From the antenna", format!("{near:.0} to {far:.0} nm")),
    ] {
        if !value.is_empty() {
            write!(body, "<div><dt>{term}</dt><dd>{}</dd></div>", escape(&value))?;
        }
    }
    let rows: Vec<_> = points.iter().map(|p| (p.t, p.lat, p.lon, p.alt, p.gs)).collect();
    write!(
        body,
        "</dl><script type=application/json id=flight-trail>{}</script>",
        serde_json::to_string(&rows)?,
    )?;
    Ok(Some(Page { title: title(&flight), path: format!("{id}/"), body }))
}

pub fn missing() -> Page {
    Page {
        title: "No such flight".into(),
        path: String::new(),
        body: "<p>That flight is not in the log. <a href=/flights/>See the rare ones</a>.</p>".into(),
    }
}

/// Same bands as the live radar.
fn band(alt: i32) -> usize {
    [10_000, 25_000, 40_000].iter().filter(|&&floor| alt >= floor).count()
}

/// One path per stretch of altitude, sharing end points so the line stays whole.
fn paths(points: &[Point], at: impl Fn(usize) -> (f64, f64)) -> String {
    let mut out = String::new();
    let mut current = None;
    for i in 1..points.len() {
        let next = band(points[i].alt);
        if current != Some(next) {
            let (x, y) = at(i - 1);
            let close = if current.is_some() { "\"/>" } else { "" };
            let _ = write!(out, "{close}<path class=a{next} d=\"M{x:.1} {y:.1}");
            current = Some(next);
        }
        let (x, y) = at(i);
        let _ = write!(out, "L{x:.1} {y:.1}");
    }
    if current.is_some() {
        out += "\"/>";
    }
    out
}

/// The trail alone, north up, scaled to fit, with a dot where it was last heard.
fn signature(points: &[Point]) -> String {
    const WIDTH: f64 = 240.0;
    const HEIGHT: f64 = 160.0;
    const PAD: f64 = 14.0;
    const FOOT: f64 = 16.0; // room for the scale bar
    let flat = flatten(points);
    let Some(&end) = flat.last() else { return String::new() };
    let (mut left, mut right, mut bottom, mut top) = (end.0, end.0, end.1, end.1);
    for &(x, y) in &flat {
        (left, right) = (left.min(x), right.max(x));
        (bottom, top) = (bottom.min(y), top.max(y));
    }
    let (width, height) = (WIDTH - 2.0 * PAD, HEIGHT - 2.0 * PAD - FOOT);
    let scale = (width / (right - left).max(0.1)).min(height / (top - bottom).max(0.1));
    let at = |(x, y): (f64, f64)| {
        (
            PAD + width / 2.0 + (x - (left + right) / 2.0) * scale,
            PAD + height / 2.0 - (y - (top + bottom) / 2.0) * scale,
        )
    };
    let bar = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0]
        .into_iter()
        .rfind(|nm| nm * scale <= width / 3.0)
        .unwrap_or(0.1);
    let (x, y) = at(end);
    let base = HEIGHT - 8.0;
    format!(
        "<svg class=signature viewBox=\"0 0 {WIDTH} {HEIGHT}\" role=img \
         aria-label=\"Ground track\">{}<circle cx={x:.1} cy={y:.1} r=4 class=a{} />\
         <path class=scale d=\"M{PAD} {base}h{:.1}\"/><text x={:.1} y={}>{bar} nm</text></svg>",
        paths(points, |i| at(flat[i])),
        points.last().map_or(0, |p| band(p.alt)),
        bar * scale,
        PAD + bar * scale + 5.0,
        base + 3.5,
    )
}

/// Altitude over time. The labels are HTML so they keep their size when the drawing stretches.
fn profile(points: &[Point]) -> String {
    let (Some(first), Some(last)) = (points.first(), points.last()) else { return String::new() };
    let peak = points.iter().map(|p| p.alt).max().unwrap_or(0).max(1000);
    let step = [500, 1000, 2000, 5000, 10_000, 20_000]
        .into_iter()
        .find(|step| peak / step < 5)
        .unwrap_or(20_000);
    let top = (peak / step + 1) * step;
    let span = (last.t - first.t).max(1) as f64;
    let mut out = String::from("<figure class=profile><figcaption>Altitude, ft</figcaption><div>");
    for level in (0..=top).step_by(step as usize) {
        let _ = write!(
            out,
            "<span style=\"bottom:{:.1}%\">{}</span>",
            level as f64 * 100.0 / top as f64,
            thousands(level as u32),
        );
    }
    let line = paths(points, |i| {
        let p = points[i];
        (
            (p.t - first.t) as f64 * 1000.0 / span,
            100.0 - p.alt.max(0) as f64 * 100.0 / top as f64,
        )
    });
    let _ = write!(
        out,
        "<svg viewBox=\"0 0 1000 100\" preserveAspectRatio=none role=img \
         aria-label=\"Altitude over time\" data-top={top}>{line}</svg></div>\
         <p><time>{}</time><output></output><time>{}</time></p></figure>",
        local(first.t).strftime("%H:%M"),
        local(last.t).strftime("%H:%M"),
    );
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::tests::sample;
    use crate::track::tests::{fly, trail_of};

    const SHELL: &str = "<title>Rare flights over Denver</title>\
        <meta content=https://kcirtap.io/flights/ property=og:url><a href=/flights/>Rare Flights</a>\
        <h1>Rare flights over Denver</h1><flight-log>offline</flight-log><footer>";

    #[test]
    fn a_flight_page_takes_over_the_shell() {
        let page = Page { title: "A & B".into(), path: "7/".into(), body: "<p>hi</p>".into() };
        let html = fill(SHELL, &page).unwrap();
        assert!(html.contains("<title>A &amp; B</title>"));
        assert!(html.contains("content=https://kcirtap.io/flights/7/ "));
        assert!(html.contains("<a href=/flights/>Rare Flights</a>"));
        assert!(html.contains("<flight-log><p>hi</p></flight-log><footer>"));
        assert!(!html.contains("offline"));
    }

    #[test]
    fn a_shell_without_a_slot_is_refused() {
        assert!(fill("<html>", &missing()).is_none());
    }

    #[test]
    fn pages_render_and_escape() {
        let (db, mut stats) = sample();
        db.execute("UPDATE airframe SET name = '<script>' WHERE addr = ?", [0x4CC001]).unwrap();
        let trail = trail_of(0x4CC001, "ICE671", fly(&[(0.0, 0.0), (40.0, 10.0)]));
        let id = log::record(&db, &mut stats, trail).unwrap().unwrap().id;
        let index = index(&db, &stats, None).unwrap().body;
        assert!(index.contains("&lt;script&gt;") && !index.contains("<script>"));
        assert!(index.contains(&format!("href=/flights/{id}/")));
        assert!(index.contains("Icelandair · ICE671"));
        assert!(flight(&db, &stats, id).unwrap().unwrap().body.contains("Registered in"));
        assert!(flight(&db, &stats, id + 1).unwrap().is_none());
    }

    #[test]
    fn old_days_are_thinned_to_what_was_shown() {
        let (db, mut stats) = sample();
        let trail = trail_of(0x4CC001, "ICE671", fly(&[(0.0, 0.0), (40.0, 10.0)]));
        log::record(&db, &mut stats, trail).unwrap();
        for _ in 0..PER_DAY + 2 {
            db.execute(
                "INSERT INTO flight SELECT NULL, addr, started, ended, callsign, reg, type, name,
                    operator, country, tag, emergency, max_alt, max_gs, loops, legs, trail
                 FROM flight LIMIT 1",
                [],
            )
            .unwrap();
        }
        thin(&db, &stats, 86400).unwrap();
        assert_eq!(log::kept(&db).unwrap().len(), PER_DAY + 3);
        thin(&db, &stats, 30 * 86400).unwrap();
        assert_eq!(log::kept(&db).unwrap().len(), PER_DAY);
        assert_eq!(log::stats(&db).unwrap().total as usize, PER_DAY + 3);
    }

    #[test]
    fn an_aircraft_is_listed_once_with_its_best_flight() {
        let make = |addr, score, day| Scored {
            flight: Flight { addr, ..Flight::default() },
            score,
            reasons: vec![],
            day: Date::constant(2026, 12, day),
        };
        let (flights, days, best) =
            choose(vec![make(1, 10.0, 26), make(1, 12.0, 25), make(2, 11.0, 26), make(3, 1.0, 26)]);
        assert_eq!(best.len(), 2);
        assert_eq!(days.len(), 2);
        assert_eq!(flights[days[0][0]].flight.addr, 2);
        assert_eq!(flights[days[1][0]].score, 12.0);
    }
}
