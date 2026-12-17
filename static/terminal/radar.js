import Pbf from './pbf.js';

function aircraft(tag, plane, pbf) {
    if (tag === 1) plane.id = pbf.readVarint().toString(16).toUpperCase();
    if (tag === 2) plane.flight = pbf.readString().replace(/[^A-Z0-9-]/gi, '');
    if (tag === 5) plane.altitude = pbf.readVarint(true);
    if (tag === 8) plane.lat = pbf.readDouble();
    if (tag === 9) plane.lon = pbf.readDouble();
    if (tag === 23) plane.speed = pbf.readVarint();
}

export function decode(bytes) {
    const pbf = new Pbf(bytes.byteOffset ? Uint8Array.from(bytes) : bytes);
    const planes = [];
    let timestamp;
    pbf.readFields((tag, _, reader) => {
        if (tag === 1) timestamp = reader.readVarint();
        if (tag !== 15) return;
        const end = reader.readVarint() + reader.pos;
        const p = reader.readFields(aircraft, {}, end);
        if (!Number.isFinite(p.lat) || !Number.isFinite(p.lon)) return;
        const x = (p.lon + 105.02) * 60 * Math.cos(39.77 * Math.PI / 180);
        const y = (p.lat - 39.77) * 60;
        planes.push({ ...p, x, y, range: Math.round(Math.hypot(x, y)) });
    });
    if (!timestamp) throw Error('No timestamp');
    return { time: timestamp * 1000, planes: planes.sort((a, b) => a.range - b.range) };
}

// One in-flight request and one five-second cache shared by all SSH viewers.
let pending, expires = 0;
export function feed() {
    if (Date.now() >= expires) {
        expires = Date.now() + 5000;
        pending = fetch('/api/radar/data/aircraft.pb', {
            signal: AbortSignal.timeout(4500), cache: 'no-store', redirect: 'error',
        }).then(async response => {
            if (!response.ok) throw Error('No feed');
            return decode(new Uint8Array(await response.arrayBuffer()));
        });
    }
    return pending;
}

export function radar(data, width, height, offset) {
    if (!data) return ['Contacting receiver…'];
    if (data.error) return ['Receiver unavailable', 'Retrying in 5 seconds…'];
    const { planes, time } = data;
    const stale = Date.now() - time > 60000;
    const lines = [(stale ? 'STALE' : 'ADS-B') + ' · ' + planes.length + ' aircraft · ' +
        new Date(time).toISOString().slice(11,19) + 'Z'];
    const rows = Math.min(13, Math.floor(height / 2));
    if (rows >= 5 && width >= 30) {
        const cx = Math.floor((width - 2) / 2), cy = Math.floor(rows / 2);
        const grid = Array.from({ length: rows }, () => Array(cx * 2 + 1).fill(' '));
        const scale = Math.max(20, Math.ceil((planes[planes.length - 1]?.range || 0) / 20) * 20);
        for (const plane of planes) {
            const row = cy - Math.round(plane.y / scale * (cy - 1));
            const col = cx + Math.round(plane.x / scale * (cx - 1));
            if (grid[row]) grid[row][col] = '*';
        }
        grid[cy][cx] = '+';
        grid[0][cx] = 'N';
        lines.push(...grid.map(row => row.join('')), '+ receiver   * aircraft');
    }
    lines.push('Flight     Alt ft    kt   nm');
    for (const p of planes.slice(offset)) {
        lines.push((p.flight || p.id || '?').padEnd(10) + String(p.altitude ?? '-').padStart(7)
            + String(p.speed ?? '-').padStart(6) + String(p.range).padStart(5));
    }
    return lines;
}
