// Turns a flight page's drawing into a map, and ties the altitude chart to it.
// The page is complete without this: the service has already drawn the trail and the facts.

const LEAFLET = 'https://unpkg.com/leaflet@1.9.4/dist/leaflet';
const PROTOMAPS = 'https://unpkg.com/protomaps-leaflet@5.1.0/dist/protomaps-leaflet.js';

const data = document.querySelector('#flight-trail');
if (data) start(JSON.parse(data.textContent));

function script(src) {
    return new Promise((resolve, reject) => {
        const tag = Object.assign(document.createElement('script'), { src, onload: resolve, onerror: reject });
        document.head.append(tag);
    });
}

function band(alt) {
    return [10000, 25000, 40000].filter(floor => alt >= floor).length;
}

// Rows are [seconds, latitude, longitude, feet, knots].
async function start(trail) {
    let marker;
    readout(trail, row => marker?.setLatLng([row[1], row[2]]));

    document.head.append(Object.assign(document.createElement('link'), { rel: 'stylesheet', href: LEAFLET + '.css' }));
    await script(LEAFLET + '.js');
    await script(PROTOMAPS);
    await script(document.querySelector('#flights-js').dataset.basemap);

    const box = document.querySelector('#flight-map');
    box.replaceChildren();
    const map = L.map(box, { scrollWheelZoom: false });
    addBasemap(map);
    let line = [];
    trail.forEach((row, i) => {
        const point = [row[1], row[2]];
        const next = trail[i + 1];
        line.push(point);
        // Break the line where the altitude band changes, sharing the corner point.
        if (i > 0 && (!next || band(next[3]) !== band(row[3]))) {
            L.polyline(line, { className: 'a' + band(row[3]) }).addTo(map);
            line = [point];
        }
    });
    const last = trail[trail.length - 1];
    marker = L.circleMarker([last[1], last[2]], { radius: 6, className: 'flight-now' }).addTo(map);
    map.fitBounds(L.latLngBounds(trail.map(row => [row[1], row[2]])), { padding: [24, 24], maxZoom: 13 });
}

function readout(trail, onRow) {
    const plot = document.querySelector('.profile > div');
    const output = document.querySelector('.profile output');
    const first = trail[0][0];
    const span = trail[trail.length - 1][0] - first || 1;
    const clock = new Intl.DateTimeFormat('en-GB', { timeZone: 'America/Denver', timeStyle: 'short' });
    const hair = document.createElement('i');
    let index = trail.length - 1;

    function show(i) {
        index = Math.max(0, Math.min(trail.length - 1, i));
        const row = trail[index];
        hair.style.left = (row[0] - first) / span * 100 + '%';
        if (!hair.isConnected) plot.append(hair);
        const speed = row[4] ? `${row[4]} kt · ` : ''; // zero means the speed was not heard
        output.textContent = `${row[3].toLocaleString('en-US')} ft · ${speed}${clock.format(row[0] * 1000)}`;
        onRow(row);
    }

    show(index);
    plot.tabIndex = 0;
    plot.setAttribute('role', 'slider');
    plot.setAttribute('aria-label', 'Position along the flight');
    plot.addEventListener('pointermove', event => {
        const rect = plot.getBoundingClientRect();
        const t = first + (event.clientX - rect.left) / rect.width * span;
        let nearest = 0;
        trail.forEach((row, i) => {
            if (Math.abs(row[0] - t) < Math.abs(trail[nearest][0] - t)) nearest = i;
        });
        show(nearest);
    });
    plot.addEventListener('keydown', event => {
        const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
        if (!step) return;
        event.preventDefault();
        show(index + step);
    });
}
