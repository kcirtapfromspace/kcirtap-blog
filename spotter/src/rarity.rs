//! How unusual a flight is, in bits: 10 bits is a one-in-a-thousand flight.
//!
//! Every trait is compared with all the flights this receiver has logged, so "rare" means rare
//! here, and it fades by itself when something becomes a regular. Each rate starts from a prior
//! worth `PRIOR` flights, which keeps the first days from calling everything unique.

use crate::log::Flight;
use std::collections::HashMap;

const PRIOR: f64 = 500.0;

#[derive(Default)]
pub struct Stats {
    pub total: u32,
    types: HashMap<String, u32>,
    operators: HashMap<String, u32>,
    countries: HashMap<String, u32>,
    tags: HashMap<String, u32>,
    emergencies: u32,
    /// Flights by thousands of feet, tens of knots, loops and legs.
    alt: Tail,
    gs: Tail,
    loops: Tail,
    legs: Tail,
    /// Airframes on record worldwide, by type.
    pub fleet: HashMap<String, u32>,
    pub fleet_total: u32,
}

#[derive(Default)]
struct Tail(Vec<u32>);

impl Tail {
    fn add(&mut self, value: u32) {
        let value = value.min(200) as usize;
        if self.0.len() <= value {
            self.0.resize(value + 1, 0);
        }
        self.0[value] += 1;
    }

    fn at_least(&self, value: u32) -> u32 {
        self.0.iter().skip(value.min(200) as usize).sum()
    }
}

pub struct Reason {
    pub bits: f64,
    pub text: String,
}

impl Stats {
    pub fn new(fleet: HashMap<String, u32>) -> Self {
        Stats { fleet_total: fleet.values().sum(), fleet, ..Stats::default() }
    }

    pub fn types_seen(&self) -> usize {
        self.types.len()
    }

    pub fn add(&mut self, flight: &Flight) {
        self.total += 1;
        for (counts, key) in [
            (&mut self.types, &flight.icao_type),
            (&mut self.operators, &flight.operator),
            (&mut self.countries, &flight.country),
            (&mut self.tags, &flight.tag),
        ] {
            if !key.is_empty() {
                *counts.entry(key.clone()).or_default() += 1;
            }
        }
        self.emergencies += (flight.emergency != 0) as u32;
        self.alt.add(flight.shape.max_alt.max(0) as u32 / 1000);
        self.gs.add(flight.shape.max_gs.max(0) as u32 / 10);
        self.loops.add(flight.shape.loops);
        self.legs.add(flight.shape.legs);
    }

    fn bits(&self, count: u32, prior: f64) -> f64 {
        // `count` includes the flight itself once it is logged, so it is never below one.
        let rate = (count.max(1) as f64 + PRIOR * prior) / (self.total as f64 + PRIOR);
        -rate.min(1.0).log2()
    }

    /// Reasons, strongest first, and the score they add up to.
    pub fn score(&self, flight: &Flight) -> (f64, Vec<Reason>) {
        let mut reasons = vec![];
        let mut add = |weight: f64, bits: f64, text: String| {
            reasons.push(Reason { bits: weight * bits, text })
        };
        let seen = |counts: &HashMap<String, u32>, key: &str| counts.get(key).copied().unwrap_or(0);
        let one_of = |count: u32| match count {
            0 | 1 => "the only one logged here".to_string(),
            2..=20 => format!("one of {count} logged here"),
            _ => format!("about 1 in {} flights here", thousands(self.total / count)),
        };

        if !flight.icao_type.is_empty() && flight.icao_type != "ZZZZ" {
            let (count, fleet) = (seen(&self.types, &flight.icao_type), seen(&self.fleet, &flight.icao_type));
            let prior = fleet.max(1) as f64 / self.fleet_total.max(1) as f64;
            let text = match fleet {
                1..=200 => format!("Rare type: {fleet} on record worldwide, {}", one_of(count)),
                _ => format!("Rare type: {}", one_of(count)),
            };
            add(1.0, self.bits(count, prior), text);
        }
        if !flight.tag.is_empty() {
            let count = seen(&self.tags, &flight.tag);
            add(0.8, self.bits(count, 0.02), format!("{}: {}", flight.tag, one_of(count)));
        }
        if !flight.country.is_empty() && flight.country != "United States" {
            let count = seen(&self.countries, &flight.country);
            add(0.7, self.bits(count, 0.005), format!("{} registration: {}", flight.country, one_of(count)));
        }
        if !flight.operator.is_empty() {
            let count = seen(&self.operators, &flight.operator);
            add(0.5, self.bits(count, 0.02), format!("{}: {}", flight.operator, one_of(count)));
        }
        if flight.emergency != 0 {
            let meaning = match flight.emergency {
                0x7500 => "unlawful interference",
                0x7600 => "radio failure",
                _ => "general emergency",
            };
            let text = format!("Squawked {:04x}, the code for {meaning}", flight.emergency);
            add(1.0, self.bits(self.emergencies, 0.002), text);
        }

        let shape = &flight.shape;
        if shape.loops >= 2 {
            let prior = 0.15 * 0.75f64.powi(shape.loops as i32);
            add(1.0, self.bits(self.loops.at_least(shape.loops), prior), format!("Circled {} times", shape.loops));
        }
        if shape.legs >= 4 {
            let prior = 0.1 * 0.7f64.powi(shape.legs as i32);
            let text = format!("Flew {} back-and-forth passes", shape.legs);
            add(1.0, self.bits(self.legs.at_least(shape.legs), prior), text);
        }
        if shape.max_alt >= 45_000 {
            let prior = 2f64.powf((38_000 - shape.max_alt) as f64 / 1500.0);
            let text = format!("Reached {} ft", thousands(shape.max_alt as u32));
            add(0.8, self.bits(self.alt.at_least(shape.max_alt as u32 / 1000), prior), text);
        }
        if shape.max_gs >= 600 {
            let prior = 2f64.powf((520 - shape.max_gs) as f64 / 15.0);
            let text = format!("Reached {} kt over the ground", shape.max_gs);
            add(0.6, self.bits(self.gs.at_least(shape.max_gs as u32 / 10), prior), text);
        }

        reasons.sort_by(|a, b| b.bits.total_cmp(&a.bits));
        // Traits overlap (a U-2 is also military and high), so each further one counts half.
        let score = reasons.iter().rev().fold(0.0, |sum, reason| reason.bits + sum / 2.0);
        reasons.retain(|reason| reason.bits >= 3.0);
        reasons.truncate(3);
        (score, reasons)
    }
}

pub fn thousands(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::Shape;

    fn flight(icao_type: &str) -> Flight {
        Flight { icao_type: icao_type.into(), country: "United States".into(), ..Flight::default() }
    }

    fn stats() -> Stats {
        Stats::new(HashMap::from([("B738".into(), 5000), ("C172".into(), 25000), ("WB57".into(), 3)]))
    }

    #[test]
    fn on_day_one_worldwide_rarity_decides() {
        let stats = stats();
        assert!(stats.score(&flight("WB57")).0 > stats.score(&flight("B738")).0 + 5.0);
    }

    #[test]
    fn a_regular_stops_being_rare() {
        let mut stats = stats();
        (0..2000).for_each(|_| stats.add(&flight("B738")));
        stats.add(&flight("WB57"));
        let once = stats.score(&flight("WB57")).0;
        (0..200).for_each(|_| stats.add(&flight("WB57")));
        assert!(once > 10.0);
        assert!(stats.score(&flight("WB57")).0 < 5.0);
    }

    #[test]
    fn more_circles_score_higher() {
        let mut stats = stats();
        (0..500).for_each(|_| stats.add(&flight("C172")));
        let circling = |loops| {
            stats.score(&Flight { shape: Shape { loops, ..Shape::default() }, ..flight("C172") }).0
        };
        assert!(circling(20) > circling(3));
        assert!(circling(3) > circling(0));
    }

    #[test]
    fn thousands_are_separated() {
        assert_eq!([thousands(999), thousands(1000), thousands(1234567)], ["999", "1,000", "1,234,567"]);
    }
}
