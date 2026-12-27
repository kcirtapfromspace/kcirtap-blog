// The self-hosted map shared by /radar/ and /flights/. Needs Leaflet and protomaps-leaflet first.
(function () {
    var darkMq = window.matchMedia('(prefers-color-scheme: dark)');

    // Self-hosted Protomaps basemap, served by the in-cluster `basemap` deployment
    // through nginx at /tiles/. Replaces CARTO here, and the OSM Foundation's
    // donated tile servers on radar.kcirtap.io: a public, auto-refreshing radar
    // page is heavy unattributed traffic under the OSM Tile Usage Policy, and
    // Cloudflare's `Referrer-Policy: same-origin` stripped the Referer that would
    // have identified us. Self-hosting drops the third-party dependency entirely.
    //
    // protomaps-leaflet v5 has no named themes: paintRules/labelRules take a
    // flavor object, so the palettes live here, tuned to keep aircraft markers
    // and trails the highest-contrast thing on the map.
    // Two sources: a small worldwide archive so the map is never blank wherever it
    // opens or pans, plus the detailed regional extract over the receiver's range.
    var BASEMAP_WORLD = '/tiles/world-z6.pmtiles';
    var BASEMAP_REGION = '/tiles/denver-z11.pmtiles';
    var ATTRIB = '<a href="https://protomaps.com">Protomaps</a> &copy; ' +
                 '<a href="https://www.openstreetmap.org/copyright">OpenStreetMap</a>';

    var DARK_FLAVOR = {
        earth: '#15181d', glacier: '#1d222a', water: '#0d1117',
        sand: '#1c1f25', beach: '#1c1f25',
        wood_a: '#161b18', wood_b: '#18201a', scrub_a: '#171b18', scrub_b: '#191e1a',
        park_a: '#161d19', park_b: '#18211c',
        buildings: '#20242b', industrial: '#1d2027', pedestrian: '#1b1f25',
        pier: '#232830', railway: '#2a2f38', runway: '#39404b',
        aerodrome: '#1a1e24', hospital: '#1e2128', school: '#1e2128', zoo: '#1b211c',
        major: '#2c323c', boundaries: '#3c4450',
        landcover: {
            grassland: '#161c17', barren: '#1c1f24', urban_area: '#1b1f25',
            farmland: '#171c18', wood: '#161b18', scrub: '#171b18',
            glacier: '#1d222a', sand: '#1c1f25'
        },
        city_label: '#8b94a3', city_label_halo: '#0d1117',
        state_label: '#6b7483', state_label_halo: '#0d1117',
        country_label: '#9aa3b2', ocean_label: '#2f3a47',
        roads_label_major: '#78818f', roads_label_major_halo: '#0d1117',
        roads_label_minor: '#646d7a', roads_label_minor_halo: '#0d1117'
    };

    var LIGHT_FLAVOR = {
        earth: '#f7f6f3', glacier: '#e8edf2', water: '#d4e2ee',
        sand: '#f2efe6', beach: '#f5f0e2',
        wood_a: '#e6ece1', wood_b: '#dfe8d9', scrub_a: '#e9ede2', scrub_b: '#e3e9dc',
        park_a: '#e4efe2', park_b: '#dcebd9',
        buildings: '#e6e3dd', industrial: '#eeeae2', pedestrian: '#eeebe5',
        pier: '#e4e1db', railway: '#d8d4cc', runway: '#e0dcd4',
        aerodrome: '#eceae4', hospital: '#f2e9e9', school: '#f1eee6', zoo: '#e8efe4',
        major: '#ffffff', boundaries: '#a9aeb5',
        landcover: {
            grassland: '#e6ece1', barren: '#f0ede5', urban_area: '#eeebe5',
            farmland: '#eaefe0', wood: '#e6ece1', scrub: '#e9ede2',
            glacier: '#e8edf2', sand: '#f2efe6'
        },
        city_label: '#4a5058', city_label_halo: '#f7f6f3',
        state_label: '#71777f', state_label_halo: '#f7f6f3',
        country_label: '#3d434a', ocean_label: '#7d97ab',
        roads_label_major: '#61676f', roads_label_major_halo: '#ffffff',
        roads_label_minor: '#7b818a', roads_label_minor_halo: '#ffffff'
    };

    // paintRules/labelRules build rules for a single unnamed source, so tag a copy
    // per source to drive both.
    function forSource(rules, src) {
        return rules.map(function (r) {
            var copy = {};
            for (var k in r) { copy[k] = r[k]; }
            copy.dataSource = src;
            return copy;
        });
    }

    function basemapLayer(flavor) {
        var paint = protomapsL.paintRules(flavor);
        var label = protomapsL.labelRules(flavor, 'en');
        return protomapsL.leafletLayer({
            sources: {
                world: { url: BASEMAP_WORLD, maxDataZoom: 6 },
                region: { url: BASEMAP_REGION, maxDataZoom: 11 }
            },
            paintRules: forSource(paint, 'world').concat(forSource(paint, 'region')),
            labelRules: forSource(label, 'world').concat(forSource(label, 'region')),
            attribution: ATTRIB
        });
    }

    // Adds the basemap to a Leaflet map and keeps it in step with the light or dark theme.
    window.addBasemap = function (map) {
        var darkTiles = basemapLayer(DARK_FLAVOR);
        var lightTiles = basemapLayer(LIGHT_FLAVOR);
        var activeTiles = darkMq.matches ? darkTiles : lightTiles;
        activeTiles.addTo(map);

        darkMq.addEventListener('change', function (e) {
            map.removeLayer(activeTiles);
            activeTiles = e.matches ? darkTiles : lightTiles;
            activeTiles.addTo(map);
        });
    };
})();
