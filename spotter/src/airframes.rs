//! Who an ICAO address belongs to. Three public lists, refreshed weekly into SQLite.

use anyhow::Context;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};

const AIRFRAMES: &str = "https://github.com/wiedehopf/tar1090-db/raw/csv/aircraft.csv.gz";
const NOTABLE: &str =
    "https://raw.githubusercontent.com/sdr-enthusiasts/plane-alert-db/main/plane-alert-db.csv";
const WEEK: i64 = 7 * 86400;

#[derive(Debug, Default, PartialEq)]
pub struct Airframe {
    pub reg: String,
    pub icao_type: String,
    pub name: String,
    /// The owner asked not to be tracked in public (FAA LADD or PIA). Counted, never published.
    pub private: bool,
    pub tag: String,
    /// Named only when it is an institution, never a private owner.
    pub operator: String,
    pub country: String,
}

pub fn create_tables(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS airframe(
            addr INTEGER PRIMARY KEY, reg TEXT, type TEXT, name TEXT, military INT, private INT);
         CREATE TABLE IF NOT EXISTS notable(
            addr INTEGER PRIMARY KEY, reg TEXT, type TEXT, name TEXT, operator TEXT, tag TEXT);
         CREATE TABLE IF NOT EXISTS airline(code TEXT PRIMARY KEY, name TEXT);
         CREATE TABLE IF NOT EXISTS refreshed(only INTEGER PRIMARY KEY CHECK (only = 1), at INT);",
    )
}

pub fn stale(db: &Connection, now: i64) -> rusqlite::Result<bool> {
    let at: Option<i64> =
        db.query_row("SELECT at FROM refreshed", [], |row| row.get(0)).optional()?;
    Ok(at.is_none_or(|at| now - at > WEEK))
}

/// All or nothing: a failed download leaves last week's lists in place.
pub fn refresh(
    db: &mut Connection,
    agent: &ureq::Agent,
    airlines_url: &str,
    now: i64,
) -> anyhow::Result<()> {
    let get = |url: &str| -> anyhow::Result<Vec<u8>> {
        let mut response = agent.get(url).call().with_context(|| format!("fetching {url}"))?;
        Ok(response.body_mut().with_config().limit(64 << 20).read_to_vec()?)
    };
    let (airframes, notable, airlines) = (get(AIRFRAMES)?, get(NOTABLE)?, get(airlines_url)?);

    let tx = db.transaction()?;
    tx.execute_batch("DELETE FROM airframe; DELETE FROM notable; DELETE FROM airline;")?;
    let count = load_airframes(&tx, &airframes)?;
    // Guards against an empty or moved file replacing a good list.
    anyhow::ensure!(count > 100_000, "only {count} airframes in {AIRFRAMES}");
    load_notable(&tx, &notable)?;
    let airlines: HashMap<String, Vec<String>> = serde_json::from_slice(&airlines)?;
    for (code, fields) in &airlines {
        tx.execute("INSERT INTO airline VALUES (?, ?)", params![code, fields.first()])?;
    }
    tx.execute("INSERT OR REPLACE INTO refreshed VALUES (1, ?)", [now])?;
    tx.commit()?;
    println!("airframe lists refreshed: {count} airframes, {} airlines", airlines.len());
    Ok(())
}

/// `icao;registration;type;flags;description;year;owner;`. The owner column is not stored.
fn load_airframes(db: &Connection, gz: &[u8]) -> anyhow::Result<usize> {
    let mut insert = db.prepare("INSERT OR REPLACE INTO airframe VALUES (?, ?, ?, ?, ?, ?)")?;
    let mut count = 0;
    for line in BufReader::new(flate2::read::GzDecoder::new(gz)).split(b'\n') {
        let line = String::from_utf8_lossy(&line?).into_owned();
        let fields: Vec<&str> = line.trim_end().split(';').collect();
        let (&[icao, reg, icao_type, flags, name], Ok(addr)) =
            (&fields[..fields.len().min(5)], u32::from_str_radix(fields[0], 16))
        else {
            continue;
        };
        let _ = icao;
        let flag = |i: usize| flags.as_bytes().get(i) == Some(&b'1');
        insert.execute(params![addr, reg, icao_type, name, flag(0), flag(2) || flag(3)])?;
        count += 1;
    }
    Ok(count)
}

/// Plain labels for the institutional part of plane-alert-db's joke categories. The rest are
/// mostly private jets, sorted by who is thought to own them, and are ignored.
fn tag(group: &str, category: &str) -> Option<&'static str> {
    Some(match (group, category) {
        (_, "Oxcart") => return None,
        (_, "Historic") => "Historic aircraft",
        ("Mil", _) => "Military",
        ("Pol", _) => "Police",
        ("Gov", _) => "Government",
        (_, "Aerial Firefighter") => "Firefighting",
        (_, "Flying Doctors") => "Air ambulance",
        (_, "Ptolemy would be proud") => "Aerial survey",
        (_, "Dogs with Jobs") => "Special mission",
        (_, "Hired Gun") => "Military contractor",
        (_, "Big Hello") => "Heavy-lift helicopter",
        (_, "Gas Bags") => "Airship",
        (_, "UAV") => "Uncrewed aircraft",
        (_, "Aerobatic Teams") => "Display team",
        (_, "Radiohead" | "Distinctive" | "You came here in that thing?") => "Oddity",
        _ => return None,
    })
}

fn load_notable(db: &Connection, csv: &[u8]) -> anyhow::Result<()> {
    let mut insert = db.prepare("INSERT OR REPLACE INTO notable VALUES (?, ?, ?, ?, ?, ?)")?;
    for row in csv::ReaderBuilder::new().flexible(true).from_reader(csv).records() {
        let row = row?;
        let field = |i: usize| row.get(i).unwrap_or("").trim();
        let (Ok(addr), Some(tag)) = (u32::from_str_radix(field(0), 16), tag(field(5), field(9)))
        else {
            continue;
        };
        let operator = match field(2) {
            name if name.contains("Private") || name.contains("Unknown") => "",
            name => name,
        };
        insert.execute(params![addr, field(1), field(4), field(3), operator, tag])?;
    }
    Ok(())
}

pub fn identify(db: &Connection, addr: u32, callsign: &str) -> rusqlite::Result<Airframe> {
    let mut found = db
        .prepare_cached("SELECT reg, type, name, military, private FROM airframe WHERE addr = ?")?
        .query_row([addr], |row| {
            Ok(Airframe {
                reg: row.get(0)?,
                icao_type: row.get(1)?,
                name: tidy(&row.get::<_, String>(2)?),
                tag: if row.get(3)? { "Military".into() } else { String::new() },
                private: row.get(4)?,
                ..Airframe::default()
            })
        })
        .optional()?
        .unwrap_or_default();

    if (0xADF7C8..=0xAFFFFF).contains(&addr) {
        found.tag = "Military".into(); // the block the US gives its armed forces
    }
    let notable = db
        .prepare_cached("SELECT reg, type, name, operator, tag FROM notable WHERE addr = ?")?
        .query_row([addr], |row| {
            Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get::<_, String>(4)?])
        })
        .optional()?;
    if let Some([reg, icao_type, name, operator, tag]) = notable {
        let fill = |slot: &mut String, value| {
            if slot.is_empty() {
                *slot = value;
            }
        };
        fill(&mut found.reg, reg);
        fill(&mut found.icao_type, icao_type);
        fill(&mut found.name, name);
        (found.operator, found.tag) = (operator, tag);
    }
    // State aircraft are public business. The opt-out exists for private owners.
    if matches!(found.tag.as_str(), "Military" | "Government" | "Police") {
        found.private = false;
    }

    // Airline callsigns are three letters and a number. Registrations like N123AB don't match.
    if found.operator.is_empty()
        && let Some((code, rest)) = callsign.split_at_checked(3)
        && code.bytes().all(|b| b.is_ascii_uppercase())
        && rest.starts_with(|c: char| c.is_ascii_digit())
    {
        found.operator = db
            .prepare_cached("SELECT name FROM airline WHERE code = ?")?
            .query_row([code], |row| row.get(0))
            .optional()?
            .unwrap_or_default();
    }
    found.country = country(addr).into();
    Ok(found)
}

/// Airframes on record for each type, and in total.
pub fn fleet(db: &Connection) -> rusqlite::Result<HashMap<String, u32>> {
    db.prepare("SELECT type, count(*) FROM airframe WHERE type != '' GROUP BY type")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

fn country(addr: u32) -> &'static str {
    // Smaller blocks inside larger ones come first in the file.
    include_str!("countries.tsv")
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let mut bound = || u32::from_str_radix(fields.next()?, 16).ok();
            let range = bound()?..=bound()?;
            Some((range, fields.next()?))
        })
        .find(|(range, _)| range.contains(&addr))
        .map_or("", |(_, name)| name)
}

/// The list shouts its manufacturers: "BOEING 737-800", "DASSAULT Falcon 900".
fn tidy(name: &str) -> String {
    let word = |word: &str| match word {
        "MCDONNELL" => "McDonnell".into(),
        _ if word.len() > 3 && word.bytes().all(|b| b.is_ascii_uppercase()) => {
            word[..1].to_string() + &word[1..].to_ascii_lowercase()
        }
        _ => word.to_string(),
    };
    name.split_whitespace().map(word).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    pub fn sample() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        create_tables(&db).unwrap();
        let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
        gz.write_all(
            b"A00001;N1AA;C172;00;CESSNA 172 Skyhawk;1999;SOME PERSON;\n\
              A00002;N2AA;GLF6;0001;GULFSTREAM G650;2015;SOMEBODY LLC;\n\
              A00003;N3AA;C130;0001;LOCKHEED C-130 Hercules;1980;;\n\
              4CC001;TF-AAA;B752;00;BOEING 757-200;1995;ICELANDAIR;\n",
        )
        .unwrap();
        assert_eq!(load_airframes(&db, &gz.finish().unwrap()).unwrap(), 4);
        load_notable(
            &db,
            b"$ICAO,$Registration,$Operator,$Type,$ICAO Type,#CMPG,$Tag 1,$#Tag 2,$#Tag 3,Category,$#Link\n\
              A00003,N3AA,Forest Service,C-130,C130,Gov,,,,Governments,\n\
              A00004,N4AA,Fire Co,Air Tractor 802,AT8T,Civ,,,,Aerial Firefighter,\n\
              A00005,N5AA,Famous Person,Global,GLEX,Civ,,,,Joe Cool,\n",
        )
        .unwrap();
        db.execute("INSERT INTO airline VALUES ('ICE', 'Icelandair')", []).unwrap();
        db
    }

    #[test]
    fn identifies_airlines_and_countries() {
        let found = identify(&sample(), 0x4CC001, "ICE671").unwrap();
        assert_eq!((&*found.operator, &*found.country), ("Icelandair", "Iceland"));
        assert_eq!(found.name, "Boeing 757-200");
    }

    #[test]
    fn a_registration_used_as_a_callsign_is_not_an_airline() {
        assert_eq!(identify(&sample(), 0xA00001, "N1AA").unwrap().operator, "");
    }

    #[test]
    fn opt_outs_are_private_unless_the_state_is_flying() {
        let db = sample();
        assert!(identify(&db, 0xA00002, "").unwrap().private);
        let state = identify(&db, 0xA00003, "").unwrap();
        assert!(!state.private);
        assert_eq!((&*state.tag, &*state.operator), ("Government", "Forest Service"));
    }

    #[test]
    fn celebrity_jets_get_no_tag_or_owner() {
        let found = identify(&sample(), 0xA00005, "").unwrap();
        assert_eq!((&*found.tag, &*found.operator), ("", ""));
    }

    #[test]
    fn us_military_addresses_need_no_list() {
        assert_eq!(identify(&sample(), 0xAE1234, "").unwrap().tag, "Military");
    }
}
