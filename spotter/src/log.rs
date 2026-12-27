//! The flight log: one row per flight for the statistics, plus the trail when it might be shown.

use crate::airframes::{self, Airframe};
use crate::rarity::Stats;
use crate::track::{Point, Shape, Trail, shape, simplify};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::path::Path;

/// Flights scoring below this never reach the page, so their trails are not kept.
pub const KEEP_BITS: f64 = 9.0;
/// Older flights stop counting towards what is normal, unless they are on the page.
const REMEMBER: i64 = 400 * 86400;

#[derive(Clone, Debug, Default)]
pub struct Flight {
    pub id: i64,
    pub addr: u32,
    pub started: i64,
    pub ended: i64,
    pub callsign: String,
    pub reg: String,
    pub icao_type: String,
    pub name: String,
    pub operator: String,
    pub country: String,
    pub tag: String,
    pub emergency: u32,
    pub shape: Shape,
}

pub fn open(dir: &Path) -> anyhow::Result<Connection> {
    let db = Connection::open(dir.join("spotter.db"))?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "temp_store", "MEMORY")?; // the container has no /tmp
    db.busy_timeout(std::time::Duration::from_secs(30))?;
    airframes::create_tables(&db)?;
    create_table(&db)?;
    Ok(db)
}

fn create_table(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS flight(
            id INTEGER PRIMARY KEY, addr INT, started INT, ended INT, callsign TEXT, reg TEXT,
            type TEXT, name TEXT, operator TEXT, country TEXT, tag TEXT, emergency INT,
            max_alt INT, max_gs INT, loops INT, legs INT, trail TEXT);
         CREATE INDEX IF NOT EXISTS flight_ended ON flight(ended);
         CREATE INDEX IF NOT EXISTS flight_kept ON flight(ended) WHERE trail IS NOT NULL;",
    )
}

const COLUMNS: &str = "id, addr, started, ended, callsign, reg, type, name, operator, country, tag, \
     emergency, max_alt, max_gs, loops, legs";

fn read(row: &Row) -> rusqlite::Result<Flight> {
    Ok(Flight {
        id: row.get(0)?,
        addr: row.get(1)?,
        started: row.get(2)?,
        ended: row.get(3)?,
        callsign: row.get(4)?,
        reg: row.get(5)?,
        icao_type: row.get(6)?,
        name: row.get(7)?,
        operator: row.get(8)?,
        country: row.get(9)?,
        tag: row.get(10)?,
        emergency: row.get(11)?,
        shape: Shape {
            max_alt: row.get(12)?,
            max_gs: row.get(13)?,
            loops: row.get(14)?,
            legs: row.get(15)?,
        },
    })
}

pub fn stats(db: &Connection) -> rusqlite::Result<Stats> {
    let mut stats = Stats::new(airframes::fleet(db)?);
    let mut query = db.prepare(&format!("SELECT {COLUMNS} FROM flight"))?;
    for flight in query.query_map([], read)? {
        stats.add(&flight?);
    }
    Ok(stats)
}

/// Logs a finished flight. Returns it unless there was too little to go on.
pub fn record(db: &Connection, stats: &mut Stats, trail: Trail) -> rusqlite::Result<Option<Flight>> {
    let points = &trail.points;
    let (Some(first), Some(last)) = (points.first(), points.last()) else { return Ok(None) };
    if points.len() < 5 || last.t - first.t < 60 {
        return Ok(None);
    }
    let Airframe { reg, icao_type, name, private, tag, operator, country } =
        airframes::identify(db, trail.addr, &trail.callsign)?;
    let mut flight = Flight {
        id: 0,
        addr: trail.addr,
        started: first.t,
        ended: last.t,
        callsign: trail.callsign,
        reg,
        icao_type,
        name,
        operator,
        country,
        tag,
        emergency: trail.emergency,
        shape: shape(points),
    };
    if private {
        // Enough to know what is normal here, and nothing that says who it was.
        flight.addr = 0;
        flight.callsign.clear();
        flight.reg.clear();
    }
    stats.add(&flight);
    let keep = !private && points.len() >= 20 && stats.score(&flight).0 >= KEEP_BITS;
    db.execute(
        "INSERT INTO flight(addr, started, ended, callsign, reg, type, name, operator, country, tag,
            emergency, max_alt, max_gs, loops, legs, trail)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            flight.addr, flight.started, flight.ended, flight.callsign, flight.reg,
            flight.icao_type, flight.name, flight.operator, flight.country, flight.tag,
            flight.emergency, flight.shape.max_alt, flight.shape.max_gs, flight.shape.loops,
            flight.shape.legs, keep.then(|| write_trail(&simplify(points))),
        ],
    )?;
    flight.id = db.last_insert_rowid();
    Ok(Some(flight))
}

pub fn forget_old(db: &Connection, now: i64) -> rusqlite::Result<usize> {
    db.execute("DELETE FROM flight WHERE ended < ? AND trail IS NULL", [now - REMEMBER])
}

/// Flights with a trail, newest first.
pub fn kept(db: &Connection) -> rusqlite::Result<Vec<Flight>> {
    db.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM flight WHERE trail IS NOT NULL ORDER BY ended DESC"
    ))?
    .query_map([], read)?
    .collect()
}

pub fn find(db: &Connection, id: i64) -> rusqlite::Result<Option<Flight>> {
    db.prepare_cached(&format!("SELECT {COLUMNS} FROM flight WHERE id = ? AND trail IS NOT NULL"))?
        .query_row([id], read)
        .optional()
}

/// `[[seconds, lat, lon, feet, knots], ...]`, also what the page's map reads.
fn write_trail(points: &[Point]) -> String {
    let rows: Vec<String> = points
        .iter()
        .map(|p| format!("[{},{:.4},{:.4},{},{}]", p.t, p.lat, p.lon, p.alt, p.gs))
        .collect();
    format!("[{}]", rows.join(","))
}

pub fn trail(db: &Connection, id: i64) -> anyhow::Result<Vec<Point>> {
    let text: String = db
        .prepare_cached("SELECT trail FROM flight WHERE id = ?")?
        .query_row([id], |row| row.get(0))?;
    let rows: Vec<(i64, f64, f64, i32, u32)> = serde_json::from_str(&text)?;
    Ok(rows.into_iter().map(|(t, lat, lon, alt, gs)| Point { t, lat, lon, alt, gs }).collect())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::track::tests::{fly, trail_of};

    pub fn sample() -> (Connection, Stats) {
        let db = airframes::tests::sample();
        create_table(&db).unwrap();
        let mut stats = stats(&db).unwrap();
        stats.fleet_total = 600_000; // otherwise four aircraft are the whole world
        (db, stats)
    }

    #[test]
    fn a_rare_flight_keeps_its_trail() {
        let (db, mut stats) = sample();
        let trail_in = trail_of(0x4CC001, "ICE671", fly(&[(0.0, 0.0), (40.0, 10.0)]));
        let flight = record(&db, &mut stats, trail_in).unwrap().unwrap();
        assert_eq!(kept(&db).unwrap()[0].id, flight.id);
        assert!(trail(&db, flight.id).unwrap().len() >= 2);
        assert_eq!(super::stats(&db).unwrap().total, 1);
    }

    #[test]
    fn an_opted_out_flight_is_counted_but_anonymous_and_unpublished() {
        let (db, mut stats) = sample();
        let trail_in = trail_of(0xA00002, "N2AA", fly(&[(0.0, 0.0), (40.0, 10.0)]));
        record(&db, &mut stats, trail_in).unwrap().unwrap();
        assert_eq!(stats.total, 1);
        assert!(kept(&db).unwrap().is_empty());
        let row: (u32, String, String, Option<String>) = db
            .query_row("SELECT addr, callsign, reg, trail FROM flight", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .unwrap();
        assert_eq!(row, (0, String::new(), String::new(), None));
    }

    #[test]
    fn a_glimpse_is_not_a_flight() {
        let (db, mut stats) = sample();
        let mut points = fly(&[(0.0, 0.0), (40.0, 10.0)]);
        points.truncate(4);
        assert!(record(&db, &mut stats, trail_of(0xA00001, "", points)).unwrap().is_none());
        assert_eq!(stats.total, 0);
    }
}
