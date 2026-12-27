//! Turns five-second snapshots into finished flights, and measures the shape of each trail.

use crate::feed::{Aircraft, Update};
use std::collections::HashMap;

/// An aircraft not heard for this long has left. If it returns, that is a new flight.
const GAP: i64 = 600;
/// Faster than anything that flies here, so a bigger jump is a bad position.
const MAX_KT: f64 = 1500.0;
/// Snapshots in a row (about 30 s) before an emergency squawk counts.
const EMERGENCY_POLLS: u32 = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub t: i64,
    pub lat: f64,
    pub lon: f64,
    pub alt: i32,
    pub gs: u32,
}

#[derive(Default)]
pub struct Trail {
    pub addr: u32,
    pub callsign: String,
    pub points: Vec<Point>,
    pub emergency: u32,
    emergency_run: u32,
    rejected: u32,
}

#[derive(Default)]
pub struct Tracker {
    live: HashMap<u32, Trail>,
}

impl Tracker {
    /// Adds a snapshot and returns the flights that ended before it.
    pub fn ingest(&mut self, update: &Update) -> Vec<Trail> {
        let now = update.now as i64;
        let gone = |trail: &Trail| trail.points.last().is_none_or(|p| now - p.t > GAP);
        let ended = self.live.extract_if(|_, trail| gone(trail)).map(|(_, trail)| trail).collect();
        for aircraft in &update.aircraft {
            let on_ground = aircraft.air_ground == 1;
            let has_position = aircraft.lat != 0.0 || aircraft.lon != 0.0;
            if aircraft.addr_type > 2 || on_ground || !has_position || aircraft.seen_pos > 15 {
                continue;
            }
            self.live
                .entry(aircraft.addr)
                .or_insert_with(|| Trail { addr: aircraft.addr, ..Trail::default() })
                .add(aircraft, now - aircraft.seen_pos as i64);
        }
        ended
    }

    /// Everything still in the air, for shutdown and for the end of a replay.
    pub fn drain(&mut self) -> Vec<Trail> {
        self.live.drain().map(|(_, trail)| trail).collect()
    }
}

impl Trail {
    fn add(&mut self, aircraft: &Aircraft, t: i64) {
        // The callsign comes off the air and ends up in HTML, so keep only what it can hold.
        let callsign: String =
            aircraft.flight.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect();
        if !callsign.is_empty() {
            self.callsign = callsign.to_ascii_uppercase();
        }

        self.emergency_run = match aircraft.squawk {
            0x7500 | 0x7600 | 0x7700 => self.emergency_run + 1,
            _ => 0,
        };
        if self.emergency_run >= EMERGENCY_POLLS {
            self.emergency = aircraft.squawk;
        }

        let last = self.points.last().copied();
        let mut point =
            Point { t, lat: aircraft.lat, lon: aircraft.lon, alt: aircraft.alt_baro, gs: aircraft.gs };
        if let Some(last) = last {
            // The feed omits unknown values, which decode as zero.
            if point.alt == 0 {
                point.alt = last.alt;
            }
            if t <= last.t || (point.lat == last.lat && point.lon == last.lon) {
                return;
            }
            let knots = distance_nm((last.lat, last.lon), (point.lat, point.lon)) * 3600.0
                / (t - last.t) as f64;
            if knots > MAX_KT {
                self.rejected += 1;
                if self.rejected < 3 {
                    return;
                }
                // Three in a row agree with each other: the trail so far was the bad part.
                self.points.clear();
            }
        }
        self.rejected = 0;
        self.points.push(point);
    }
}

pub fn distance_nm(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (lat1, lat2) = (a.0.to_radians(), b.0.to_radians());
    let (dlat, dlon) = (lat2 - lat1, (b.1 - a.1).to_radians());
    let h = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
    2.0 * 3440.065 * h.sqrt().asin()
}

/// Nautical miles east and north of the trail's first point. Flat is fine at this range.
pub fn flatten(points: &[Point]) -> Vec<(f64, f64)> {
    let Some(first) = points.first() else { return vec![] };
    let mid = points.iter().map(|p| p.lat).sum::<f64>() / points.len() as f64;
    let shrink = mid.to_radians().cos();
    points
        .iter()
        .map(|p| ((p.lon - first.lon) * 60.0 * shrink, (p.lat - first.lat) * 60.0))
        .collect()
}

/// Highest value that at least three points reached, so one bad reading cannot set a record.
fn sustained_max(values: impl Iterator<Item = i32>) -> i32 {
    let mut values: Vec<i32> = values.collect();
    values.sort_unstable_by(|a, b| b.cmp(a));
    values.get(2).or(values.last()).copied().unwrap_or(0)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub max_alt: i32,
    pub max_gs: i32,
    /// Full circles in one direction.
    pub loops: u32,
    /// Straight passes, each flown back along the last one.
    pub legs: u32,
}

/// Turn from one heading to another, -180 to 180 degrees.
fn turn(from: f64, to: f64) -> f64 {
    (to - from + 540.0).rem_euclid(360.0) - 180.0
}

pub fn shape(points: &[Point]) -> Shape {
    let flat = flatten(points);
    // Headings between points at least 0.15 nm apart. Closer than that, position noise and
    // hovering look like turns.
    let mut headings: Vec<(f64, f64)> = vec![];
    let mut anchor = 0;
    for i in 1..flat.len() {
        let (dx, dy) = (flat[i].0 - flat[anchor].0, flat[i].1 - flat[anchor].1);
        let length = dx.hypot(dy);
        if length >= 0.15 {
            headings.push((dx.atan2(dy).to_degrees(), length));
            anchor = i;
        }
    }

    // Net turning: circles add up, while S-turns and wandering cancel out.
    let (mut heading, mut low, mut high) = (0.0f64, 0.0f64, 0.0f64);
    for pair in headings.windows(2) {
        heading += turn(pair[0].0, pair[1].0);
        low = low.min(heading);
        high = high.max(heading);
    }

    // Straight runs of 2.5 nm or more, then the longest chain where each one reverses the last.
    let mut runs: Vec<f64> = vec![];
    let (mut start, mut length) = (0, 0.0);
    for i in 0..=headings.len() {
        if i < headings.len() && turn(headings[start].0, headings[i].0).abs() <= 15.0 {
            length += headings[i].1;
            continue;
        }
        if length >= 2.5 {
            runs.push(headings[start + (i - start) / 2].0);
        }
        if i < headings.len() {
            (start, length) = (i, headings[i].1);
        }
    }
    let (mut legs, mut chain) = (0, 1);
    for pair in runs.windows(2) {
        chain = if turn(pair[0], pair[1]).abs() >= 160.0 { chain + 1 } else { 1 };
        legs = legs.max(chain);
    }

    Shape {
        max_alt: sustained_max(points.iter().map(|p| p.alt)),
        max_gs: sustained_max(points.iter().map(|p| p.gs as i32)),
        loops: ((high - low) / 360.0) as u32,
        legs,
    }
}

/// Drops points that don't change the drawing (Douglas-Peucker over position and altitude).
pub fn simplify(points: &[Point]) -> Vec<Point> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let flat = flatten(points);
    let span = |axis: fn(&(f64, f64)) -> f64| {
        let values = flat.iter().map(axis);
        values.clone().fold(f64::MIN, f64::max) - values.fold(f64::MAX, f64::min)
    };
    let tolerance = (span(|p| p.0).max(span(|p| p.1)) / 500.0).max(0.01);
    // 250 ft of altitude counts as much as one tolerance of distance.
    let space: Vec<[f64; 3]> = flat
        .iter()
        .zip(points)
        .map(|(&(x, y), p)| [x, y, p.alt as f64 / 250.0 * tolerance])
        .collect();
    let mut keep = vec![false; points.len()];
    (keep[0], keep[points.len() - 1]) = (true, true);
    let mut spans = vec![(0, points.len() - 1)];
    while let Some((a, b)) = spans.pop() {
        let far = (a + 1..b)
            .map(|i| (i, off_line(space[i], space[a], space[b])))
            .max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((i, distance)) = far
            && distance > tolerance
        {
            keep[i] = true;
            spans.extend([(a, i), (i, b)]);
        }
    }
    points.iter().zip(keep).filter(|(_, keep)| *keep).map(|(p, _)| *p).collect()
}

fn off_line(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let sub = |u: [f64; 3], v: [f64; 3]| [u[0] - v[0], u[1] - v[1], u[2] - v[2]];
    let dot = |u: [f64; 3], v: [f64; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
    let (ab, ap) = (sub(b, a), sub(p, a));
    let t = if dot(ab, ab) == 0.0 { 0.0 } else { (dot(ap, ab) / dot(ab, ab)).clamp(0.0, 1.0) };
    let gap = sub(ap, [ab[0] * t, ab[1] * t, ab[2] * t]);
    dot(gap, gap).sqrt()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A trail flown at 120 kt through points given in nautical miles, one fix every five seconds.
    pub fn fly(corners: &[(f64, f64)]) -> Vec<Point> {
        let step = 120.0 / 3600.0 * 5.0;
        let mut points = vec![];
        for pair in corners.windows(2) {
            let (dx, dy) = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
            let steps = (dx.hypot(dy) / step).ceil().max(1.0) as usize;
            for i in 0..steps {
                let f = i as f64 / steps as f64;
                points.push(Point {
                    t: points.len() as i64 * 5,
                    lat: 39.0 + (pair[0].1 + dy * f) / 60.0,
                    lon: -105.0 + (pair[0].0 + dx * f) / 60.0 / 39f64.to_radians().cos(),
                    alt: 9000,
                    gs: 120,
                });
            }
        }
        points
    }

    pub fn trail_of(addr: u32, callsign: &str, points: Vec<Point>) -> Trail {
        Trail { addr, callsign: callsign.into(), points, ..Trail::default() }
    }

    fn circle(turns: f64) -> Vec<(f64, f64)> {
        (0..=(turns * 24.0) as usize)
            .map(|i| (i as f64 / 24.0 * std::f64::consts::TAU).sin_cos())
            .collect()
    }

    #[test]
    fn straight_flight_has_no_loops_or_legs() {
        let shape = shape(&fly(&[(0.0, 0.0), (60.0, 20.0)]));
        assert_eq!((shape.loops, shape.legs), (0, 0));
    }

    #[test]
    fn circles_are_counted_in_either_direction() {
        assert_eq!(shape(&fly(&circle(5.3))).loops, 5);
        let mirrored: Vec<_> = circle(5.3).into_iter().map(|(x, y)| (-x, y)).collect();
        assert_eq!(shape(&fly(&mirrored)).loops, 5);
    }

    #[test]
    fn survey_grid_counts_passes_not_loops() {
        let mut corners = vec![];
        for row in 0..8 {
            let (a, b) = if row % 2 == 0 { (0.0, 10.0) } else { (10.0, 0.0) };
            corners.extend([(a, row as f64 * 0.5), (b, row as f64 * 0.5)]);
        }
        let shape = shape(&fly(&corners));
        assert_eq!((shape.loops, shape.legs), (0, 8));
    }

    #[test]
    fn one_bad_reading_does_not_set_a_record() {
        let mut points = fly(&[(0.0, 0.0), (10.0, 0.0)]);
        points[5].alt = 99_000;
        assert_eq!(shape(&points).max_alt, 9000);
    }

    #[test]
    fn simplify_keeps_the_ends_and_the_corners() {
        let points = fly(&[(0.0, 0.0), (20.0, 0.0), (20.0, 20.0)]);
        let simple = simplify(&points);
        assert_eq!(simple.len(), 3);
        assert_eq!((simple[0], simple[2]), (points[0], points[points.len() - 1]));
    }

    fn heard(lat: f64, squawk: u32) -> Aircraft {
        Aircraft { addr: 0xA12345, lat, lon: -105.0, alt_baro: 9000, squawk, ..Default::default() }
    }

    fn snapshot(now: u64, aircraft: Aircraft) -> Update {
        Update { now, aircraft: vec![aircraft] }
    }

    #[test]
    fn a_long_silence_ends_the_flight() {
        let mut tracker = Tracker::default();
        assert!(tracker.ingest(&snapshot(1000, heard(39.0, 0))).is_empty());
        assert!(tracker.ingest(&snapshot(1500, heard(39.1, 0))).is_empty());
        let ended = tracker.ingest(&snapshot(2200, heard(39.2, 0)));
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].points.len(), 2);
        assert_eq!(tracker.drain()[0].points.len(), 1);
    }

    #[test]
    fn impossible_jumps_are_dropped() {
        let mut tracker = Tracker::default();
        for (i, lat) in [39.0, 39.01, 45.0, 39.02].into_iter().enumerate() {
            tracker.ingest(&snapshot(1000 + i as u64 * 5, heard(lat, 0)));
        }
        assert_eq!(tracker.drain()[0].points.len(), 3);
    }

    #[test]
    fn emergency_needs_to_last() {
        let run = |polls: u64| {
            let mut tracker = Tracker::default();
            for i in 0..polls {
                tracker.ingest(&snapshot(1000 + i * 5, heard(39.0 + i as f64 / 1000.0, 0x7700)));
            }
            tracker.drain()[0].emergency
        };
        assert_eq!(run(3), 0);
        assert_eq!(run(8), 0x7700);
    }

    #[test]
    fn callsigns_are_stripped_to_letters_and_digits() {
        let mut tracker = Tracker::default();
        let aircraft = Aircraft { flight: "<b>N1&  ".into(), ..heard(39.0, 0) };
        tracker.ingest(&snapshot(1000, aircraft));
        assert_eq!(tracker.drain()[0].callsign, "BN1");
    }
}
