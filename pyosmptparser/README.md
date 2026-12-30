# pyosmptparser

Python bindings for [osmptparser](https://github.com/cualbondi/osmptparser), a fast, parallel parser that reads public transport (PTv2) relations and areas (administrative boundaries, or any tag filter) from an OpenStreetMap `.pbf` extract, reconnects broken/disconnected ways with some tolerance and returns each route as an ordered geometry plus its stops, and each area as a multipolygon.

pypi package: https://pypi.org/project/pyosmptparser/

Live web tool: [Cualbondi PTv2 route checker and fixer](https://cualbondi.com/osmptv2-broken/) ([Cualbondi](https://cualbondi.com/)).

## Install

```
pip install pyosmptparser
```

Prebuilt wheels are published for Linux (glibc >= 2.28 and musl, x86_64 and aarch64), macOS (Intel and Apple Silicon) and Windows, for any CPython >= 3.9 (abi3). Other platforms build from the sdist, which needs a Rust toolchain.

## Usage

```python
import pyosmptparser

p = pyosmptparser.Parser.new_ptv2('ecuador-latest.osm.pbf')   # all PTv2 route relations
pts = p.get_public_transports()

for pt in pts:
    pt.id            # osm relation id
    pt.tags          # dict of osm tags, e.g. pt.tags['name']
    pt.info          # dict of osm metadata: version, timestamp (epoch seconds), changeset, uid, user
    pt.geometry      # list of linestrings, each a list of (lon, lat); 1 linestring when fully joined
    pt.stops         # list of Node(id, lon, lat, tags, role) in relation member order; role is the osm member role ('stop', 'platform', ...)
    pt.checker       # is the relation mapped as PTv2 asks: {'checks': [...], 'issues': [...]}
    pt.converter     # workarounds needed to build the geometry: {'checks': [...], 'issues': [...]}
    pt.route_master_ids  # list of route_master relation ids this route belongs to
    pt.stop_area_ids     # list of stop_area relation ids linked to this route's stops/platforms
```

To also get the normalized linked PTv2 entities (`route_master`, `stop_area`, `station`, `stop_area_group`), each parsed and checked once:

```python
pt_set = p.get_public_transport_set()
pt_set.routes            # list[PublicTransport]
pt_set.route_masters     # list[RouteMaster]   (.id, .tags, .info, .members, .checker)
pt_set.stop_areas        # list[StopArea]      (.id, .tags, .info, .members, .station_ids, .stop_area_group_ids, .checker)
pt_set.stations          # list[Station]       (.id, .id_type, .tags, .info, .geometry_type, .geometry, .checker)
pt_set.stop_area_groups  # list[StopAreaGroup] (.id, .tags, .info, .members, .checker)
```

`checker` and `converter` are the reports of osmptparser as dicts, see [its README](https://github.com/cualbondi/osmptparser#ptv2-options-and-reports) for every check:

```python
for check in pt.checker['checks']:
    check['check'], check['group'], check['category'], check['status']   # 'ways_sorted', 'ways', 'ptv2', 'error'
for issue in pt.checker['issues']:
    issue['check'], issue['severity'], issue['message']
    issue.get('drift')   # 'relaxed' or 'contradicted' where the checker drifts from the 2011 proposal
    issue['elements']                                                    # [{'type': 'way', 'id': 111}, ...]
    issue['bbox']                                                        # [minLon, minLat, maxLon, maxLat]
    issue['data']                                                        # machine-readable details

broken = any(c['check'] == 'broken' and c['status'] == 'error' for c in pt.converter['checks'])
```

Options are the [osmptparser options](https://github.com/cualbondi/osmptparser#options), as a dict or a JSON string. An unknown key raises `ValueError`.

```python
options = {
    'modes': ['bus', 'trolleybus'],                           # route=* values loaded
    'check': {'stops_near_route': {'max_distance_m': 50}},    # False: do not check, pt.checker is None
    # 'check': {'strict_2011': True}                          # judge by the 2011 PTv2 proposal alone
    'convert': {'workarounds': {                              # False: do not convert, pt.converter is None
        'join_gaps': {'max_gap_m': 500},                      # default 150
        'remove_duplicates': False,
    }},
}
pyosmptparser.Parser.new_ptv2('ecuador-latest.osm.pbf', options=options)
```

The file can also be OSM JSON (Overpass) or OSM XML (the `/full` download of a relation); the format is detected from its content.

Areas (administrative boundaries, or any tag filter):

```python
p = pyosmptparser.Parser.new_aa('portugal-latest.osm.pbf')    # name & admin_level & boundary=administrative
areas = p.get_areas(150)                                      # bridge gaps up to 150 m

for area in areas:
    area.id          # osm id
    area.id_type     # 'r' for a relation, 'w' for a standalone closed way with the tags
    area.tags        # dict of osm tags, e.g. area.tags['admin_level'], area.tags['name']
    area.info        # dict of osm metadata: version, timestamp (epoch seconds), changeset, uid, user
    area.geometry    # multipolygon: list of polygons, each a list of rings, each a closed list of (lon, lat);
                     # ring 0 of a polygon is the outer ring (osm role 'outer'), the rest are holes ('inner').
                     # [] when status is broken
    area.status      # ParseStatus: .code (0 ok, 101 sorted, 102 joined, 103 joined+sorted, 501 broken) and .detail
```

Rings are chained by shared nodes whatever the member order, gaps up to `gap` meters are bridged, and an area with any ring that cannot be closed is reported broken with an empty geometry. For GeoDjango/shapely: `MultiPolygon(*[Polygon(*rings) for rings in area.geometry])`.

Other constructors:

```python
pyosmptparser.Parser('file.pbf', 'route=bus,trolleybus')      # any osmptparser tag filter, see
                                                              # https://github.com/cualbondi/osmptparser#cli
pyosmptparser.Parser.new_ptv2('file.pbf', num_threads=4)      # default: all cpus
```

A missing or unreadable file raises `FileNotFoundError` / `OSError`. Set `OSMSM_VERBOSE=1` to get the parser's progress log on stderr.

See [test_pyosmptparser.py](test_pyosmptparser.py) for a complete example.

## Develop

Needs a stable Rust toolchain (https://rustup.rs) and Python >= 3.9.

```
git clone git@github.com:cualbondi/osmptparser.git
cd osmptparser/pyosmptparser
python3 -m venv .venv
source .venv/bin/activate
pip install maturin pytest

# build the extension into the venv and run the tests
maturin develop --release
pytest

# rust lint, same as CI
cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings -A clippy::ptr-arg

# build a wheel + sdist into dist/
maturin build --release --sdist --out dist
```

## Release

1. The version is the one of the `osmptparser` crate it wraps. For a new `osmptparser` release, bump `version` in root `Cargo.toml`, `pyosmptparser/Cargo.toml`, and `pyosmptparser/pyproject.toml`. For a release that only changes the bindings, keep both `Cargo.toml` files untouched and add a post-release in `pyosmptparser/pyproject.toml` (`7.2.0.post1`); `pyosmptparser.__version__` stays the wrapped version. Update `CHANGELOG.md`, commit.
2. Tag and push: `git tag -a v7.3.0 -m v7.3.0 && git push origin master v7.3.0` (or `v7.2.0.post1` for a bindings-only release).
3. The [Publish workflow](../.github/workflows/publish.yml) builds all wheels and the sdist, runs the tests, and publishes to crates.io, npm, and PyPI through trusted publishing (skipping crates.io and npm for `.post` tags).

Manual alternative: `maturin publish` with a PyPI token (`MATURIN_PYPI_TOKEN`).
