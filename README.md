# Open Street Map Public Transport Parser

A tool to parse broken/disconnected relations from openstreetmap, reconnect them with some tolerance, sort the internal points, and output them as GeoJSON linestrings.

It can understand and reconstruct
 - relations that represent public transport v2
 - ways and relations that represent areas

Blazing fast by design: every step in the process pipeline is fully parallelized for maximum speed using all available cpus by default.

Try it online in [Cualbondi's PTv2 route checker and fixer](https://cualbondi.com/osmptv2-broken/) (built by [Cualbondi](https://cualbondi.com/)).

### How it works

1. Reads data from a .pbf file, extracting ways and relations filtered by attributes specified via the `--filter` argument.
2. Processes each public transport relation as follows:
   1. Keeps only the way members that are part of the itinerary (no role, `forward`, `backward`, `hail_and_ride`); `platform*` and `stop*` way members are not travelled.
   2. Sorts all the ways within the relation based on proximity.
   3. Joins ways that share identical lat/lng coordinates at their first or last nodes, combining them into a single LineString.
   4. If multiple LineStrings remain after this step:
      - It checks for gaps.
      - If the gaps are smaller than the specified gap threshold (in meters, default: 150), they are joined into one LineString.
   5. Checks the relation, as mapped, against Public Transport v2 (see [PTv2 options and reports](#ptv2-options-and-reports)).
3. Outputs, for areas, a JSON array with one GeoJSON feature per way or relation found; for public transport, the routes and what is linked to them, each object once (see [Output](#output)):
   - For areas: a MultiPolygon feature. Ways with role `inner` are holes, every other way is part of an outer ring; rings are chained by shared nodes in any member order, a gap smaller than the threshold is bridged, and an area with any ring that cannot be closed is reported as `Broken` with no geometry.
   - For public transport: for each route a LineString representing the full path, an array of points representing the stops, and the `checker` and `converter` reports; and the route masters, stop areas, stations and stop area groups of the routes, each with its own `checker` report.

[See the blogpost](https://jperelli.com.ar/post/2019/08/12/oxidizing-cualbondi/) for a very detailed description

### Status

[![Status](https://github.com/cualbondi/osmptparser/workflows/Test/badge.svg)](https://github.com/cualbondi/osmptparser/actions)
[![codecov](https://codecov.io/gh/cualbondi/osmptparser/branch/master/graph/badge.svg)](https://codecov.io/gh/cualbondi/osmptparser)

## Try it

```
git clone git@github.com:cualbondi/osmptparser.git
wget http://download.geofabrik.de/south-america/ecuador-latest.osm.pbf
cargo run --example main ecuador-latest.osm.pbf
```

Time it

```
cargo build --release --example main && /usr/bin/time -v target/release/examples/main ecuador-latest.osm.pbf
```

## CLI

```
cargo run --release ./ecuador-latest.osm.pbf --filter "boundary=national_park"
```
you should get a json list with one geojson per area that matches with the filter

```
cargo run --release ./ecuador-latest.osm.pbf --filter-ptv2
```
you should get a json object with the `routes` (one geojson per ptv2 route containing a linestring, each stop, and the `checker` and `converter` reports) and the `route_masters`, `stop_areas`, `stations` and `stop_area_groups` linked to them

```
cargo run --release ./ecuador-latest.osm.pbf --filter-ptv2 --layout flat --format ndjson
cargo run --release ./ecuador-latest.osm.pbf --filter-ptv2 --format msgpack -o ecuador.msgpack
cargo run --release ./ecuador-latest.osm.pbf --filter-ptv2 --format sqlite -o ecuador.sqlite
```
`--layout` is `grouped` (default) or `flat`, `--format` is `json` (default), `ndjson`, `msgpack` or `sqlite`, and `-o` writes to a file instead of printing; `sqlite` needs it. See [Output](#output).

```
cargo run --release ./ecuador-latest.osm.pbf --filter-ptv2 --config options.json
```
the same, with the [options](#ptv2-options-and-reports) of the json file. `--gap` only applies to areas (`--filter`): with `--filter-ptv2` it is an error, set `convert.workarounds.join_gaps.max_gap_m` in the config file instead.

The input file can be OSM PBF, OSM JSON (as the Overpass API or the OSM API give it) or OSM XML (`.osm`, also with the unsaved edits of JOSM); the format is detected from its content, and the three give the same output.

```
cargo run --release ./route.osm --filter-ptv2
cargo run --release ./overpass.json --filter-ptv2
```

## Library

```rust
use osmptparser::{Format, Layout, Options, ParseStatus, Parser, Status};

let parser = Parser::new_aa("portugal-latest.osm.pbf", 0)?; // name&admin_level&boundary=administrative
for area in parser.get_areas(150.0) {
    // area.id_type is 'r' (relation) or 'w' (standalone closed way)
    // area.geometry: Vec<polygon>, polygon = Vec<ring>, ring = Vec<(lon, lat)>, first ring is the outer one
    if area.parse_status != ParseStatus::Broken {
        println!("{}{} {} {} polygon(s)", area.id_type, area.id, area.tags["name"], area.geometry.len());
    }
}

// Options::default() checks and converts with everything on; or Options::from_json(r#"{"check": false}"#)?
let parser = Parser::new_ptv2("portugal-latest.osm.pbf", 0, &Options::default())?;
for pt in parser.get_public_transports() {
    // pt.geometry: Vec<Vec<(lon, lat)>>; pt.stops[i].role is the member role ("stop", "platform", ...)
    // pt.checker and pt.converter: Option<Report>, None when switched off in the options
    if let Some(checker) = &pt.checker {
        let failed = checker.checks.iter().filter(|c| c.status == Status::Error).count();
        println!("{} {} checks with errors, {} issues", pt.id, failed, checker.issues.len());
    }
}

// the routes and what is linked to them, each object once: routes have route_master_ids and stop_area_ids
let set = parser.get_public_transport_set();
println!("{} routes, {} stop areas", set.routes.len(), set.stop_areas.len());
let json = set.to_text(Layout::Grouped, Format::Json)?; // or Format::Ndjson
let msgpack = set.to_msgpack(Layout::Flat);
set.write_sqlite(std::path::Path::new("portugal.sqlite"))?; // with the default `sqlite` feature

// OSM JSON or OSM XML from a file, as the pbf above, or from text already in memory
let parser = Parser::new_ptv2_from_str(&std::fs::read_to_string("route.osm")?, 1, &Options::default())?;
let parser = Parser::new_from_str(r#"{"elements": []}"#, 1, "natural=beach".to_string())?;

// raw relations with their members: Way.role / Node.role keep the osm member role
let relation = parser.get_relation_from_id(85965);
```

## Python

Python bindings live in [`pyosmptparser/`](pyosmptparser/README.md) and are published to PyPI as [pyosmptparser](https://pypi.org/project/pyosmptparser/) (`pip install pyosmptparser`).

## JavaScript (wasm)

The library builds to WebAssembly with [wasm-pack](https://github.com/wasm-bindgen/wasm-pack), to check a route in the browser while it is edited. The wasm build reads OSM JSON and OSM XML, not PBF, and uses no threads.

It is published to npm as [osmptparser](https://www.npmjs.com/package/osmptparser) on every release tag, so it can be installed with `npm install osmptparser` or imported from a CDN with no build:

```js
import init, { ptv2 } from "https://cdn.jsdelivr.net/npm/osmptparser@5.0.0/osmptparser.js";
```

To build it yourself:

```
wasm-pack build --release --target web      # or bundler, nodejs
```

```js
import init, { ptv2 } from "./pkg/osmptparser.js";

await init();
// the text of an OSM JSON or OSM XML document with the route relation, its ways and their nodes, and its stops
const data = await (await fetch("https://api.openstreetmap.org/api/0.6/relation/5317321/full.json")).text();
// the options as JSON text, "" for the defaults
const { routes, route_masters } = JSON.parse(ptv2(data, JSON.stringify({ convert: { workarounds: { join_gaps: { max_gap_m: 50 } } } })));
// one GeoJSON per route of the document, the same as --filter-ptv2 gives
console.log(routes[0].properties.checker.issues, routes[0].properties.converter.issues);
```

`layout` and `format` (`json` or `ndjson`) of the options choose the text `ptv2` returns; `ptv2_msgpack(data, options)` returns the same as a MessagePack `Uint8Array`. There is no SQLite in the wasm build.

`ptv2` throws an `Error` for a document or options it cannot read. Element ids must not be negative: give the elements created in an editor a positive placeholder id.

## PTv2 options and reports

For every public transport route two independent reports come next to the geometry:

 - `checker`: is the relation mapped as [Public Transport v2](https://wiki.openstreetmap.org/wiki/Proposal:Public_Transport) asks? It reads the relation as mapped, in member order, and never depends on the converter.
 - `converter`: could a linestring be built, and which workarounds were needed?

### Options

`Options` in the library, `--config <file.json>` in the CLI. These are the defaults:

```json
{
  "modes": ["bus", "tram", "train", "subway", "light_rail", "monorail", "trolleybus"],
  "check": {
    "stops_near_route": { "max_distance_m": 50 },
    "stop_platform_pairs_near": { "max_distance_m": 50 },
    "ways_end_near_platforms": { "max_distance_m": 30 },
    "platforms_side": { "driving_side": "right" }
  },
  "convert": {
    "workarounds": {
      "sort": true,
      "join_gaps": { "max_gap_m": 150 },
      "remove_ways": { "max_length_share": 0.02, "max_components": 2 },
      "remove_duplicates": true,
      "splice_loops": true,
      "drive_back_spurs": { "max_length_share": 0.25 },
      "cut_roundabouts": true
    }
  },
  "layout": "grouped",
  "format": "json"
}
```

The same rules at every level: a key that is omitted or `true` is on with its defaults, an object is on and its keys override the defaults, `false` is off. Unknown keys are an error.

 - `{}` checks and converts with everything on.
 - `"convert": false` only checks (the route has `"geometry": null`), `"check": false` only converts.
 - `"check": { "version_tag": false }` switches one check off; every check id below can be used.
 - `"check": { "strict_2011": true }` judges by the 2011 PTv2 proposal alone, without what [ptv2-drift.md](ptv2-drift.md) relaxes. Off when omitted.
 - `modes` are the `route=*` values loaded. `aerialway` and `ferry` can be added to the list.
 - `layout` (`grouped` or `flat`) and `format` (`json`, `ndjson`, `msgpack` or `sqlite`) are the ones of the [output](#output); `--layout` and `--format` of the CLI override them.

| Workaround | Options |
|---|---|
| `sort` | |
| `join_gaps` | `max_gap_m`: longest gap joined, in meters |
| `remove_ways` | `max_length_share`: share of the total way length that may be left out; `max_components`: only tried when the ways form at most this many disconnected groups |
| `remove_duplicates` | |
| `splice_loops` | |
| `drive_back_spurs` | `max_length_share`: share of the route length that may be driven back |
| `cut_roundabouts` | |

### Output

`--filter-ptv2` gives the routes and what is linked to them. Each object is there once, and the objects refer to each other by id:

| Kind | What is loaded | Refers to |
|---|---|---|
| `routes` | the `type=route` relations of the `modes` | `properties.route_master_ids`, `properties.stop_area_ids` |
| `route_masters` | the `type=route_master` relations with a route of the output as a member, and the ones of the `modes` with no route member at all | `members` |
| `stop_areas` | the `public_transport=stop_area` relations with a stop or platform of a route of the output as a member | `members`, `station_ids` (`{ "type", "id" }`), `stop_area_group_ids` |
| `stations` | the `public_transport=station` nodes, ways and multipolygon relations that are members of those stop areas | |
| `stop_area_groups` | the `public_transport=stop_area_group` relations with one of those stop areas as a member | `members` |

A stop area, station or group that no route leads to is not loaded. `stop_area_group` is not in the PTv2 proposal: it is loaded, and all its checks are `custom` and `info`.

A route is the GeoJSON `FeatureCollection` it always was. A station is a GeoJSON `Feature` (a `Point`, `Polygon` or `MultiPolygon`; `null` when its outline is not closed) with `id`, `id_type` (`n`, `w` or `r`), `tags`, `info` and `checker` in its `properties`. The other kinds are objects with `id`, `tags`, `info`, `members` (`{ "type", "id", "role" }`) and `checker`.

`--layout` (`layout` in the options):

```
grouped (default)                      flat
{                                      [
  "routes": [ {...}, ... ],              { "kind": "route", ... },
  "route_masters": [ {...}, ... ],       { "kind": "route_master", ... },
  "stop_areas": [ {...}, ... ],          { "kind": "stop_area", ... },
  "stations": [ {...}, ... ],            { "kind": "station", ... },
  "stop_area_groups": [ {...}, ... ]     { "kind": "stop_area_group", ... }
}                                      ]
```

`--format` (`format` in the options):

| Format | Output | Layout |
|---|---|---|
| `json` (default) | one JSON document | `grouped` or `flat` |
| `ndjson` | one object with its `kind` per line | always flat |
| `msgpack` | [MessagePack](https://msgpack.org) of the same objects | `grouped`: one map; `flat`: one object after the other, for `msgpack.Unpacker` |
| `sqlite` | a database file, `-o` is required | always the tables below |

The SQLite tables: `routes`, `route_masters`, `stop_areas`, `stations` (primary key `osm_type`, `id`) and `stop_area_groups`, with `tags_json`, `info_json`, `members_json`, `checker_json`, `converter_json` and `stops_json` as JSON text and `geometry_wkb` as WKB; and the links `route_route_masters`, `route_stop_areas`, `stop_area_stations` and `stop_area_group_stop_areas`.

```python
import json, sqlite3, msgpack
db = sqlite3.connect("ecuador.sqlite")
routes = db.execute("SELECT r.id FROM routes r JOIN route_stop_areas l ON l.route_id = r.id WHERE l.stop_area_id = ?", (3000,))
data = msgpack.unpack(open("ecuador.msgpack", "rb"))            # --layout grouped
for o in msgpack.Unpacker(open("ecuador-flat.msgpack", "rb")):  # --layout flat
    print(o["kind"])
```

Up to v5 the output was the array of routes alone: it is now `routes` of the grouped layout.

The `checker` of every object and `properties.converter` of each route (absent when switched off) have the same shape:

```json
{
  "checks": [
    { "check": "ways_sorted", "group": "ways", "category": "ptv2", "status": "error" },
    { "check": "stops_order", "group": "stops", "category": "ptv2", "status": "skipped", "reason": "ways_sorted failed" }
  ],
  "issues": [
    {
      "check": "ways_sorted",
      "group": "ways",
      "category": "ptv2",
      "severity": "error",
      "message": "way 222 does not continue from way 111",
      "elements": [{ "type": "way", "id": 111, "role": "" }, { "type": "way", "id": 222, "role": "" }],
      "bbox": [-58.381, -34.602, -58.379, -34.600],
      "data": { "reason": "not_adjacent" }
    }
  ]
}
```

 - `checks`: one entry per check, always all of them, in the order of the tables below. `status` is `ok`, `info`, `warning`, `error` (the worst severity among its issues) or `skipped`, with a `reason`: `disabled`, `<other check> failed`, or `the stops have no name` for `from_to_names`. Checker entries have a `group` and a `category`, plus a `drift` (`relaxed` or `contradicted`, also on the issues) when the rule is in the proposal but mapping practice drifted from it (see [ptv2-drift.md](ptv2-drift.md)); a `contradicted` check that does not run is `skipped` with the `reason` `contradicted`; converter entries have the v4 parse status `code` they replace, where there is one.
 - `issues`: one entry per finding. `message` is for humans and not stable. `elements` are the OSM objects involved (empty when it is about the relation itself), `bbox` is `[minLon, minLat, maxLon, maxLat]` around them (omitted when there are none, or their coordinates are not loaded), `data` has the machine-readable details.

### Checker

Every check has a `category` and a severity:

| | `error` | `warning` | `info` |
|---|---|---|---|
| `ptv2`: the rule is in the [PTv2 proposal](https://wiki.openstreetmap.org/wiki/Proposal:Public_Transport) | the proposal marks it mandatory | the proposal says "should" or "recommended" | the proposal marks it optional (no check yet) |
| `custom`: it is not (from other wiki pages, PTNA, pt_assistant, JOSM, Osmose, or ours) | the route does not work without it | tools need it to use the route | nice to have |

The checker follows current mapping practice where it drifted from the 2011 proposal: a rule that is no longer followed is `relaxed` to `info`, one that is now mapped the opposite way is `contradicted` and not reported. [ptv2-drift.md](ptv2-drift.md) has every such rule with its evidence, and the criteria to add one. `strict_2011` gives the severities of the proposal back.

An *itinerary way* is a way member with no role or `hail_and_ride` (`forward` and `backward` ways are also walked, and reported by `member_roles`). Two consecutive itinerary ways *connect* when they share a node that is an end node of both; any node of a closed way (roundabout) counts.

| Group | Check | Category | Severity | Rule | `data` |
|---|---|---|---|---|---|
| tags | `required_tags` | ptv2 | error | `type=route` and `route=*` are set | `key` |
| tags | `recommended_tags` | ptv2 | warning, info for `name` ([relaxed](ptv2-drift.md)) | `name`, `from`, `to` are set; `ref`, `operator`, `network` too unless the route is in a route_master | `key` |
| tags | `route_master` | ptv2 | warning | the route is a member of a `type=route_master` relation of the file | |
| tags | `version_tag` | custom | warning | `public_transport:version=2` | `value` |
| tags | `roundtrip` | custom | info | `roundtrip=yes` if and only if the first and last stop are the same object. Skipped with fewer than 2 stops | `value` |
| tags | `from_to_names` | custom | info | `from` is the `name` of the first stop or platform, `to` of the last. Skipped without `from`/`to` or stop names | `key`, `value`, `stop_name` |
| tags | `route_master_tags` | custom | warning | `network`, `operator`, `ref` and `colour` are the same as on each route_master of the route, and `route` is its `route_master`; a tag only one of the two has is not compared. Skipped when the route is in no route_master | `key`, `value`, `route_master`, `route_master_value` |
| tags | `route_multiple_masters` | custom | warning | the route is a member of at most one route_master | `route_masters` |
| tags | `name_format` | ptv2 ([contradicted](ptv2-drift.md)) | info, warning with `strict_2011` | a `name` written with arrows, like `<ref>: <from> => <to>` (also `->`, `→`, `⇒`), agrees with the tags: `ref` is before the colon, the first and last parts are `from` and `to`. Names are compared without what is in parentheses, and one may be a part of the other. A `name` that is not in that form is only reported with `strict_2011`. Skipped without `name` | `reason`: `form`, `ref`, `from` or `to` |
| tags | `schedule_tags` | custom | info, warning for invalid syntax | at least one of `opening_hours`, `interval` or `interval:conditional` is set (`info` when missing), and any `interval`, `interval:conditional` or `duration` follows OSM duration syntax (`warning` when invalid) | `reason`: `missing` or `invalid_value`; `key`, `value` |
| members | `member_roles` | ptv2 | warning | every role is empty, `hail_and_ride`, `stop`, `stop_entry_only`, `stop_exit_only`, `platform`, `platform_entry_only` or `platform_exit_only` | `role` |
| members | `member_order` | ptv2 | warning | all stops and platforms come before the first itinerary way | |
| members | `member_types` | ptv2 | error | stops are nodes, itinerary members are ways, a relation is only allowed as a platform | `role`, `type` |
| members | `has_ways` | ptv2 | error | at least 1 itinerary way | |
| members | `has_stops` | ptv2 | warning, info when missing stop positions ([relaxed](ptv2-drift.md)) | at least 2 stops, at least one stop member (`info` when missing), at least one platform member | `missing`: `stops`, `stop_positions` or `platforms` |
| members | `stop_platform_pairs` | ptv2 | warning | every stop member is immediately followed by a platform member | |
| members | `stop_platform_pairs_near` | custom | info | a stop and the platform right after it are at most `max_distance_m` apart | `distance_m` |
| stops | `stop_tags` | ptv2 | error, warning for a legacy tag | stops have `public_transport=stop_position`, platforms `public_transport=platform` | `role`, `public_transport` |
| stops | `stop_mode` | ptv2 | warning | a stop_position has `<route>=yes` (`bus=yes` on a bus route) | `key` |
| stops | `stops_on_ways` | ptv2 | error | every stop node is a node of an itinerary way | |
| stops | `platforms_off_ways` | custom | warning | no platform node is a node of an itinerary way | `way` |
| stops | `ways_not_platforms` | ptv2 | error | no itinerary way is tagged as a platform | `key`, `value` |
| stops | `stops_order` | ptv2 | warning | walking the ways in member order, the stops are met in member order. Skipped unless `ways_connected` and `ways_sorted` are ok | |
| stops | `route_ends_at_stops` | ptv2 | warning | the first way contains the first stop_position and the last way the last one | `end`: `first` or `last` |
| stops | `stops_near_route` | custom | info | every stop and platform is within `max_distance_m` of the nearest itinerary way | `distance_m` |
| stops | `entry_exit_roles` | custom | info | the first stop is not `*_exit_only`, the last is not `*_entry_only` | `role` |
| stops | `platform_mode` | custom | info | on bus, coach, tram and share_taxi routes, a `public_transport=platform` has `<route>=yes` | `key` |
| stops | `ways_end_at_stops` | custom | info | the first way starts at the first stop_position and the last way ends at the last one: a way that goes on beyond the stop has to be split. A closed way is never reported, a stop that is not on the way is left to `route_ends_at_stops`. Skipped unless `ways_connected` and `ways_sorted` are ok | `end`: `first` or `last` |
| stops | `ways_end_near_platforms` | custom | info | with more than one way, the start of the first way is within `max_distance_m` of the first platform and the end of the last way of the last platform. Skipped with fewer than 2 platforms and unless `ways_connected` and `ways_sorted` are ok | `end`, `distance_m` |
| stops | `platforms_order` | ptv2 | warning | walking the ways in member order, the platform nodes are passed (within 50 m) in member order. A platform farther away is left to `stops_near_route`. Skipped unless `ways_connected` and `ways_sorted` are ok | |
| stops | `platforms_side` | custom | info | on road routes, every platform node but the first and the last is on the `driving_side` of the route (`right` or `left`) at least one of the times the route passes within 50 m of it. Skipped unless `ways_connected` and `ways_sorted` are ok | `side` |
| ways | `ways_connected` | custom | error | the itinerary ways form one group connected through shared nodes; one issue per detached group | `distance_m` |
| ways | `ways_sorted` | ptv2 | error | every pair of consecutive itinerary ways connects | `reason`: `not_adjacent` or `not_at_way_end` |
| ways | `oneway_direction` | custom | info | no way is travelled against its one-way direction (never for rail routes) | `oneway` |
| ways | `way_types` | custom | info | the way fits the mode (`highway`, `railway`, `route=ferry`, `aerialway`) and is not `construction` or `proposed` | `key`, `value` |
| ways | `way_access` | custom | info | on bus routes, a way closed by `access`, `vehicle` or `motor_vehicle` allows `bus` or `psv` | `key`, `value` |
| ways | `way_suitable` | custom | info | on bus and trolleybus routes: no `footway`, `cycleway`, `path`, `pedestrian` or `steps` way unless it allows buses, no `service=driveway`, `parking_aisle`, `drive-through`, `alley` or `emergency_access` road, and no vehicle as an access value (`access=bus`) | `reason`: `highway`, `service` or `access_value`; `key`, `value` |
| ways | `way_barriers` | custom | info | no node of a way is a `barrier` closed to the route: a barrier vehicles cannot pass (not `kerb`, `toll_booth`, `bus_trap`, `cattle_grid`...) or one with `access`, `vehicle`, `motor_vehicle`, `motorcar`, `psv` or `<route>` `no` or `private`, unless a more specific one of those tags opens it | `node`, `barrier`, `key`, `value` |

The checks that need the ways are skipped when `has_ways` failed. A way listed more than once is not an issue.

### Checks of what is linked

They run with the checker of the routes (`"check": false` switches them off), once per object. The category and the severity are the ones of the proposal: *mandatory* is an error, *recommended* a warning, *optional* an info.

Route master:

| Group | Check | Category | Severity | Rule | `data` |
|---|---|---|---|---|---|
| tags | `required_tags` | ptv2 | error | `route_master=*` is set | `key` |
| tags | `recommended_tags` | ptv2 | warning | `ref`, `name`, `operator`, `network` are set | `key` |
| members | `member_types` | ptv2 | error | every member is a relation | |
| members | `member_relations` | ptv2 | error | every member relation of the file is a `type=route` with `route` equal to `route_master` | `route`, `route_master` |
| members | `member_roles` | ptv2 | error | no member has a role | |
| members | `has_routes` | ptv2 | error | at least 1 relation member | |

Stop area:

| Group | Check | Category | Severity | Rule | `data` |
|---|---|---|---|---|---|
| tags | `required_tags` | ptv2 | error | `type=public_transport` is set | `key` |
| tags | `recommended_tags` | ptv2 ([relaxed](ptv2-drift.md)) | warning; info when one of them is set; warning for each with `strict_2011` | `name` or `ref` is set (any `ref:*`, like `ref:IFOPT`, counts as `ref` except with `strict_2011`). When only one of them is, the other is reported as info | `key` |
| members | `member_roles` | ptv2 | warning | every role is empty, `stop` or `platform`; a stop position has `stop` and is a node, a platform has `platform`, a station has none | `expected` |
| members | `has_stop_position` | ptv2 | warning | at least one stop position | |
| members | `has_platform` | ptv2 | warning | at least one platform | |
| members | `trivial_stop_area` | ptv2 | warning | not a single node member: its tags can be on the node | |
| members | `routes_consistent` | custom | warning | the stop positions and the platforms of the stop area are of the same routes of the output. Not reported when one of the two sides is of no route | `only_stop_positions`, `only_platforms` |

Station:

| Group | Check | Category | Severity | Rule | `data` |
|---|---|---|---|---|---|
| tags | `area_or_building` | ptv2 ([contradicted](ptv2-drift.md)) | skipped, error with `strict_2011` | a way has `area=yes` or `building=*` | |
| tags | `recommended_tags` | ptv2 | warning | `name` is set | `key` |
| tags | `optional_tags` | ptv2 | info | `operator`, `network` are set | `key` |
| geometry | `closed_outline` | ptv2 | error | the way, or every ring of the multipolygon, is closed | |

Stop area group (not in the proposal: always `custom` and `info`):

| Group | Check | Category | Severity | Rule | `data` |
|---|---|---|---|---|---|
| tags | `required_tags` | custom | info | `type=public_transport` is set | `key` |
| tags | `recommended_tags` | custom | info | `name` is set | `key` |
| members | `member_types` | custom | info | every member is a relation without a role | |
| members | `has_stop_areas` | custom | info | at least 2 relation members | `count` |

### Converter

A warning for each workaround that was applied, an error only when no line could be built (the coordinates are then empty). A workaround that is off is `skipped` with reason `disabled`.

A closed one-way way (a roundabout, `junction=roundabout` or `junction=circular`) listed whole is cut (`cut_roundabouts`): the line follows it in its direction from the node where the route enters it to the node where the route leaves it, with no gap to join. A route that goes through it twice gets one cut for each time. The entry and the exit are the nodes where the ways listed before and after it end, or the two nodes where other ways end on it when those do not touch it.

| Check | v4 code | Issues |
|---|---|---|
| `sorted` | 101 | one |
| `gaps_joined` | 102 | one per joined gap: the node on each side, `data.distance_m` |
| `way_removed` | 104 | one: the way left out, `data.length_m` |
| `group_removed` | 105 | one: the ways left out, `data.length_m` |
| `duplicates_removed` | 106 | one: the ways listed more than once |
| `loops_spliced` | was 101 | one per loop: its ways |
| `spurs_driven_back` | was 101 | one per spur: its ways, `data.length_m` |
| `roundabouts_cut` | | one per time the route goes through a roundabout listed whole: the way, the entry node and the exit node, `data.entry_node`, `data.exit_node` |
| `broken` | 501 | one, `data.components`: number of disconnected groups |

v4 code 0 is every converter check but `roundabouts_cut` `ok`; v4 code 103 is `sorted` and `gaps_joined` both `warning`.

## Benchmark

Time to check every public transport route in the same data, compared with four other checkers. The tools run different checks on different input formats; [BENCHMARK.md](BENCHMARK.md) has the method, the caveats and all measurements.

![Wall time to check every public transport route, per tool and dataset](docs/benchmark/benchmark.svg)

## Run CI linter + recommendations + tests

```
cargo fmt -- --check && cargo clippy --all-targets -- -D warnings -A clippy::ptr-arg && cargo test
```

## Build pbf test files

`tests/areas.pbf` is built from the hand-written `tests/areas.osm` (administrative areas with outer/inner rings, an exclave, a standalone closed way and a broken ring; two bus routes and a route_master):

```
osmium cat -f pbf --overwrite -o tests/areas.pbf tests/areas.osm
```

`tests/linked.pbf` is built the same way from `tests/linked.osm` (routes with their route masters, stop areas, stations and stop area groups); `tests/linked.json` has the same elements as OSM JSON.

`tests/test.pbf` (two ptv2 routes from Ecuador):

```
wget http://download.geofabrik.de/south-america/ecuador-latest.osm.pbf
osmconvert ecuador-latest.osm.pbf -o=ecuador.o5m
osmfilter ecuador.o5m --keep= --keep-relations="@id=85965 =2030162" > test.o5m
osmconvert test.o5m -o=test.pbf
```
