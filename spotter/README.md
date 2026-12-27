# spotter

The live site runs the Blood version, `../spotter-blood`. This one is kept for going back to.

Logs every flight the home ADS-B receiver hears, scores how unusual each one is, and writes
[kcirtap.io/flights/](https://kcirtap.io/flights/). Nothing needs doing by hand.

- **Flights**: polls readsb's `aircraft.pb` every five seconds. Ten minutes of silence ends a flight.
- **Identity**: aircraft and airline lists, downloaded again every week.
- **Score**: how rare the type, operator, country, altitude, speed and trail shape are among all the
  flights logged here (`src/rarity.rs`). Regulars fade by themselves.
- **Pages**: written into the blog's own `/flights/index.html`, so they follow the site's design.
  If the service is down, nginx serves that page as it is.
- **Privacy**: aircraft on the FAA's LADD and PIA opt-out lists are counted without an address,
  callsign or registration, and are never shown.

To try a scoring change on recorded traffic, save some `aircraft.pb` snapshots in a folder and run:

    DATA_DIR=/tmp/spotter AIRLINES_URL=https://radar.kcirtap.io/db/operators.json \
      cargo run --release -- replay <folder>
