# spotter, in Blood

This is the version that runs. It logs every flight the receiver hears and writes the blog's
`/flights/` section; `../spotter/README.md` describes how it works.

`../spotter` is the same service in Rust, kept for going back. Both use the same database file and
the same `replay` command, so either can take over from the other. To go back, point the `spotter`
job in `.github/workflows/build-deploy.yaml` at `spotter`. Four differences:

- This one takes `PORT` instead of `LISTEN`.
- Only this one has aircraft photos.
- Only this one saves places for unusual paths. Rare aircraft mostly fly straight past, so up to
  three of the six places in each list go to flights that circle or fly back and forth, whatever
  their type.
- Only this one carries unfinished flights over a restart (the `airborne` table). The Rust version
  logs them at shutdown and again when they end; this one joins such halves within the hour.

Photos come from the [Planespotters.net API](https://www.planespotters.net/photo/api). Its terms
want the visitor's browser to load them (`static/flights.js`), so nothing is fetched or stored here.

Needs Blood 0.0.24 and Clang 16 or newer.

    blood pkg fetch && blood test
    blood build spotter.main -o /tmp/spotter
    DATA_DIR=/tmp/data /tmp/spotter replay DIR_OF_PB_FILES
