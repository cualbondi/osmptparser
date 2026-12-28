## v7.0.1 (2026-12-27)

Fix areas missing from the output, negated filters, false `platforms_side` issues and broken pbf files read as empty ones.

 - Fixed: the command line prints the areas that needed a repair (ways reversed or out of order, gaps joined with `--gap`), with their `parse_status`. It only printed the ones with code 0.
 - Fixed: `!key` in a filter excludes the elements that have the tag. It was ignored, also in the `!route_master` of `--filter-ptv2`.
 - Fixed: `!key=value` in a filter no longer panics: it excludes the elements with that value.
 - Fixed: `platforms_side` and `platforms_order` count both directions of a street driven out and back near a platform. They took one of them, by the rounding of the distances.
 - Fixed: a pbf that is empty, cut, not a pbf, or compressed with something other than zlib is an error. It gave empty or partial output, or a panic with bad zlib data.
 - Fixed: pbf blobs of unknown types are skipped, as the format asks. The first one ended the reading.
 - Fixed: the `lat_offset` and `lon_offset` of a pbf block are read as the format gives them, and a corrupt block no longer panics. `osm_pbf_iter` and `protobuf_iter` are now the cualbondi forks, which have the fixes.
 - Changed: faster parsing, with the same output. Only the pbf blocks with ways or nodes are read again for them, node ids are looked up in order instead of in a set, the checker skips the segments that are clearly far from a node, and the areas are encoded with all the cpus.
 - Added: `write_areas` writes the areas as the command line does.

## v7.0.0 (2026-12-26)

Report where the checker drifts from the 2011 PTv2 proposal, and stop asking for `area=yes` on station ways. Breaking release.

 - Changed **(breaking)**: `questioned` is replaced by `drift` (`relaxed` or `contradicted`) on `Check` and `Issue` and in the JSON (`"drift": "relaxed"`). `Drift` is exported at the crate root. `ptv2-questioned.md` is now `ptv2-drift.md`, with the criteria for a rule to drift and the evidence of each one.
 - Changed **(breaking)**: station `area_or_building` is `contradicted` and no longer runs (`skipped`, reason `contradicted`): a closed station way is an area without `area=yes`. An unclosed way is still an error of `closed_outline`.
 - Changed: `name_format` is `contradicted`: a `name` that is not `<ref>: <from> => <to>` is no longer reported; a `name` written with arrows is still compared with `ref`, `from` and `to` at `info`.
 - Changed: missing stop positions in `has_stops` carry `"drift": "relaxed"` (severity unchanged, `info`).
 - Changed: the missing `name` or `ref` of a stop area that has the other one (`info` since v6.1.2) carries `"drift": "relaxed"`.
 - Added: `"check": { "strict_2011": true }` (`CheckOptions::strict_2011`) restores the severities of the proposal: `area_or_building` runs as an error, and the `name` form, the missing `name` and the missing stop positions are warnings, and a stop area is asked for both `name` and `ref`.

## v6.1.2 (2026-12-26)

A stop area needs a `name` or a `ref`, not both.

 - Changed: `recommended_tags` of stop areas is one `warning` when neither `name` nor `ref` is set. When only one of them is, the other is reported as `info`.

## v6.1.1 (2026-12-24)

Parse nameless PTv2 routes, mark missing `name` as questioned info, and drop the `via`-in-`name` subcheck.

 - Changed: `ptv2_filters` no longer requires `name`, so PTv2 route relations without a `name` tag are parsed and checked.
 - Changed: missing `name` in `recommended_tags` is now reported as `Severity::Info` with `"questioned": true` (documented in `ptv2-questioned.md`).
 - Changed: removed the `via`-in-`name` subcheck from `name_format` while keeping `ref`/`from`/`to` consistency checks for arrow-formatted names.

## v6.1.0 (2026-12-24)

Anchor closed loops at the first stop and expose converter `way_order`.

 - Added: `PublicTransport::way_order` (and `way_order` in JSON/WASM output) exposing the itinerary way IDs in the order the converter walked them to build `geometry`.
 - Fixed: closed-loop route geometries (including loops spliced at unsplit roundabouts) are now rotated to start at the first stop instead of an arbitrary loop splice point, preserving loop order and avoiding misaligned stop-order warnings.

## v6.0.3 (2026-12-23)

Mark `name_format` as questioned info and fix roundtrip role comparison.

 - Changed: `name_format` check is now categorized as `questioned` (`Severity::Info`) and documented in `ptv2-questioned.md`.
 - Fixed: roundtrip stop/platform role comparison in checker.

## v6.0.2 (2026-12-23)

Skip redundant `platform_mode` info on `highway=bus_stop` bus platforms.

 - Changed: `platform_mode` no longer flags bus route platforms that already have `highway=bus_stop`.

## v6.0.1 (2026-12-23)

Downgrade missing stop positions in `has_stops` from Warning to Info.

 - Changed: `has_stops` reports missing `stop_position` members as `Severity::Info` instead of `Severity::Warning` (missing platforms and fewer than 2 stops remain warnings).

## v6.0.0 (2026-12-21)

Normalized PTv2 output with linked relations (`route_master`, `stop_area`, `station`, `stop_area_group`) and multiple output formats. Breaking release.

 - Changed **(breaking)**: `--filter-ptv2` and wasm `ptv2()` now emit a grouped JSON object (`{ "routes", "route_masters", "stop_areas", "stations", "stop_area_groups" }`) instead of a top-level route array; each route adds `route_master_ids` and `stop_area_ids` to `properties`.
 - Added: `Parser::get_public_transport_set()` returning `PublicTransportSet`, where each linked entity is parsed, checked and serialized once (`get_public_transports()` remains for routes only).
 - Added: 22 new checker rules (16 `ptv2`, 6 `custom`) across linked entities and routes: 6 on `route_master`, 7 on `stop_area`, 4 on `station`, 4 on `stop_area_group` (`custom`/`info`), plus `route_multiple_masters` on routes (59 checks total).
 - Added: `--layout grouped|flat` (default `grouped`), `--format json|ndjson|msgpack|sqlite` (default `json`), and `-o/--output` (required for `sqlite`); the same `layout`/`format` options work in `--config` JSON. SQLite output is gated behind the default `sqlite` Cargo feature (disabled on `wasm32`).
 - Added: wasm `ptv2_msgpack()` returning MessagePack bytes.

## v5.1.0 (2026-12-18)

Add `schedule_tags` checker rule

 - Added: `schedule_tags` (`group: "tags"`, `category: "custom"`): reports `info` when none of `opening_hours`, `interval` or `interval:conditional` is set, and `warning` when `interval`, `interval:conditional` or `duration` has invalid OSM duration syntax.

## v5.0.1 (2026-12-16)

Bugfix: do not emit 0 m `gaps_joined` warnings when `from_node == to_node`

 - Fixed: `join_ways` no longer records a gap in `gaps_joined` (or duplicates the shared node in the linestring) when two joined pieces share an endpoint node; `Line::joined` downgrades `Joined`/`JoinedSorted` to `Ok`/`Sorted` when no actual gaps were joined.

## v5.0.0 (2026-12-13)

PTv2 checker, converter report and options. Breaking release.

 - Changed **(breaking)**: `Parser::new_ptv2(pbf, cpus, &options)` takes the options; `Parser::get_public_transports()` lost its `gap` argument (`convert.workarounds.join_gaps.max_gap_m`).
 - Changed **(breaking)**: `PublicTransport::parse_status` and `properties.parse_status` of its GeoJSON are removed; `properties.checker` and `properties.converter` replace them. Converter checks keep the v4 `code`: 0 is every check `ok`, 103 is `sorted` and `gaps_joined` both `warning`. Routes whose loops were spliced or spurs driven back (`Sorted` before) now say so in `loops_spliced` and `spurs_driven_back`.
 - Changed **(breaking)**: CLI `--gap` only applies to areas; with `--filter-ptv2` it is an error that points to `--config`.
 - Added: `PublicTransport::checker`, a report of 36 checks of the relation against Public Transport v2 (tags, members, stops, ways), independent of the converter. See the README for every check.
 - Added: `PublicTransport::converter`, a report of the workarounds needed to build the linestring: `sorted`, `gaps_joined`, `way_removed`, `group_removed`, `duplicates_removed`, `loops_spliced`, `spurs_driven_back` and `broken`.
 - Added: `Options` (`Default`, `Options::from_json`, `serde::Deserialize`): the `route=*` `modes` loaded, the checks that run and their thresholds, and the workarounds the converter may use and their thresholds. `{}` gives the same geometry as v4.3.1 with a gap of 150 m.
 - Added: CLI `--config <file.json>` with the options of `--filter-ptv2`.
 - Added: `Relation::members` (every member in its order, relation members included), `Relation::in_route_master`, `Relation::convert` and `Relation::itinerary_ways`; `Member`, `Report`, `Check`, `Issue`, `Element`, `Status`, `Severity` and `OsmType` exported at the crate root.
 - Changed: the route feature has `"geometry": null` when `convert` is `false`.
 - Unchanged: areas (`get_areas`, `Area`, `ParseStatus`, `--gap` with `--filter`).
 - Added: OSM JSON and OSM XML input next to OSM PBF. `Parser::new`, `Parser::new_ptv2`, `Parser::new_aa` and the CLI detect the format of the file from its content; `Parser::new_from_str` and `Parser::new_ptv2_from_str` read JSON or XML text. The three formats give the same output.
 - Added: WebAssembly build (`wasm-pack build`) with a JavaScript `ptv2(data, options)` function that checks and converts the routes of an OSM JSON or OSM XML document. It has no PBF reader and no threads.
 - Changed: `cpus` of 1 runs without spawning threads.
 - Added: a route_master and a relation member in `tests/areas.osm`; `tests/v4.3.1.json` with the geometry and parse status v4.3.1 gave for every fixture.
 - Added: `category` on every checker check and issue (`Check::category`, `Issue::category`, and in the JSON): `ptv2` when the rule is in the PTv2 proposal, `custom` when it is not. `checker::CHECKS` has it as a third element.
 - Added: severities follow the category definitions of the README: `error` and `warning` for `ptv2` checks (mandatory, or recommended and "should"), `info` or `warning` for `custom` checks.
 - Added: 9 checker checks taken from PTNA, Osmose and pt_assistant (36 in total): `route_master_tags`, `name_format`, `platform_mode`, `ways_end_at_stops`, `ways_end_near_platforms`, `platforms_order`, `platforms_side`, `way_suitable` and `way_barriers`. See the README for every check.
 - Added: check options `ways_end_near_platforms.max_distance_m` (30) and `platforms_side.driving_side` (`right` or `left`); `DrivingSide` exported at the crate root.
 - Added: `Relation::route_masters` (id and tags of the `type=route_master` relations the route is a member of) and `RouteMaster`, exported at the crate root.

## v4.3.1 (2026-12-10)

Performance fix for large broken routes

 - Fixed: eliminate quadratic `Vec<Node>` cloning/dropping in `first_pass`, `join_ways`, and `sort_from_any_start` by mutating in place, skipping `join_ways` when `tolerance <= 0.0`, and testing start pieces using endpoint indices before materializing vectors.
 - Fixed: precheck connected components before `removable` retries so relations with 3+ components or disconnected removals are skipped immediately.
 - Improved: cache `out_and_back_spurs` across the zero-tolerance and gap-tolerance passes with dense endpoint indexing, and short-circuit `splice_loops` when no piece is closed.

## v4.3.0

More routes parsed instead of `Broken`

 - Fixed: a loop (turnaround block, detour) whose ways are listed apart from the route is spliced into it at their shared node, instead of leaving the route `Broken` or `Joined` with jumps to the loop.
 - Fixed: when every other sort fails, the proximity sort is tried from each piece in turn and the first order that gives one line is kept.
 - Fixed: a dead-end street (or a stem to a loop) listed once is driven out and back when nothing else sorts the route, up to a quarter of the route's length and never along a one-way street.
 - Changed: gaps are only joined when no step gives a line without joining any, so some `Joined`/`JoinedSorted` routes are now `Sorted`.
 - Changed: when gaps are joined, ways that share a node are first joined into chains and that line is kept when it is shorter, so some `Joined` routes are now `JoinedSorted`.
 - Added: `ParseStatus::WayRemoved` (code 104) and `ParseStatus::GroupRemoved` (code 105): when nothing else gives a line, one small connected way or one disconnected group of ways (at most 2% of the route's length) is left out.
 - Added: `ParseStatus::DuplicatesRemoved` (code 106): as a last try, each way is kept only the first time it is listed.
 - Changed: `Relation::flatten_ways` reverses the line when most of its one-way length is travelled against the ways (not for rail routes); the parse status does not change.
 - Added: `tests/r16408906.pbf`, `tests/r5317321.pbf`, `tests/r15671171.pbf` and `tests/r5401980.pbf` with integration tests.

## v4.2.0

Route ways by member role, chains that start in the middle

 - Changed: `Relation::flatten_ways` only travels way members with no role, `forward`, `backward` or `hail_and_ride`; `platform*` and `stop*` ways stay in `Relation::ways` but no longer break the route.
 - Added: `is_itinerary_role(role)` exported at the crate root.
 - Fixed: a route whose first way member is in the middle of the chain is no longer `Broken`; the proximity sort restarts from a way with a free endpoint (`Sorted`).
 - Added: route relations with a `platform` way member and with out-of-order members in the `tests/areas.osm` fixture, with integration tests.

## v4.1.1

Bugfix: whole files parsed

 - Fixed: parsing could stop silently partway through a .pbf file when a blob length straddled the 8 KiB read buffer; every read is now filled until the end of the file.

## v4.1.0

Deterministic output order

 - Changed: `Parser::get_public_transports`, `Parser::get_areas` and `Parser::par_map` return their results sorted by osm id (relations, then standalone ways), whatever the number of threads.

## v4.0.0

Areas as real multipolygons, relation member roles

 - **BREAKING**: `Area::geometry` is now a multipolygon, `Vec<Vec<Vec<(lon, lat)>>>` (polygons -> rings -> coordinates), and `Area::to_geojson()` outputs a `MultiPolygon` instead of a `Polygon`.
 - **BREAKING**: `Node` and `Way` have a new `role: String` field with the osm relation member role; code that constructs these structs directly must set it.
 - Added: `Relation::polygons(tolerance)` and `Way::polygons(tolerance)` build a multipolygon with outer rings and holes (`inner` role); `Parser::get_areas` uses it.
 - Added: `Node` and `Way` are now exported at the crate root.
 - Added: `tests/areas.osm` / `tests/areas.pbf` fixture and tests for `get_areas`, member roles and the ring assembly.

## v3.0.0

Bugfix and test coverage

 - **BREAKING**: `Parser::new`, `Parser::new_ptv2` and `Parser::new_aa` now return `std::io::Result<Self>` (previously it returned `Self` and panicked).
 - **BREAKING**: `ParseStatus` is now an enum (`Ok`, `Sorted`, `Joined`, `JoinedSorted`, `Broken`) instead of a struct of magic numeric codes; use `ParseStatus::code()` / `ParseStatus::detail()` for the previous `code`/`detail` values (JSON output is unchanged).
 - **BREAKING**: `Parser::get_relation_from_id` now returns `Option<Relation>` (`None` when no relation with that id was parsed) instead of panicking on a missing id.
 - **BREAKING**: `Relation::flatten_ways` and `Way::flatten_ways` now return `(Vec<Vec<Node>>, ParseStatus)` directly instead of a `Result`; they never returned `Err`, and the unused `ParseError` type was removed.
 - **BREAKING**: *[Performance +35%]*. the `tags` and `info` fields on `Node`, `Way`, `Relation`, `PublicTransport` and `Area` are now `Tags` (an exported alias for `Arc<HashMap<String, String>>`) instead of `HashMap<String, String>`. Materializing relations/ways/nodes from the cache now shares these maps via reference-count bumps instead of deep-copying them. Reading tags (`tags["key"]`, `tags.get(...)`) is unchanged; code that constructs these structs directly must wrap the maps in `Arc::new(...)`.
 - *[Performance +14%]* The u64-keyed id sets and node/way caches now use rustc-hash's `FxHashMap`/`FxHashSet` instead of the default SipHash, speeding up the millions of osm-id inserts and lookups during parsing.
 - Changed: `sort_ways` sorts by index and clones each way once.
 - Changed: updated all dependencies to their latest versions.
 - Fixed: `info.timestamp` stays in epoch seconds with osm_pbf_iter 0.2.3 (which returns milliseconds).
 - Added: `profile` example that writes a pprof flamegraph of the ptv2 pipeline.
 - Internal: CI runs on the `rust:1` image with tarpaulin and codecov-action.
 - Changed: progress logging (`START ... map, reduce, found N`) is now silent by default and only printed to stderr when the `OSMSM_VERBOSE` env var is set.
 - Fixed: `edgedistance`, `sort_ways` did not actually sort ways by proximity.
 - Fixed: empty ways from clipped extracts no longer panic the flatten pipeline; they are skipped and the geometry is reported as `Broken` when nothing usable remains.
 - Fixed: closing a linestring no longer discards the flatten workaround status; the flatten and close steps' workarounds are now unioned (e.g. a sorted ring that also needed joining now reports `JoinedSorted` instead of `Joined`).
 - Added: unit tests pinning the geometry functions (pointdistance, dist_haversine, edgedistance, first_pass, sort_ways, join_ways, close_linestring, flatten_ways).
 - Added: criterion end-to-end benchmark (`cargo bench`) over `tests/test.pbf`, measuring the full ptv2 parse+process pipeline as well as the parse and process phases separately.
 - Added: an `ecuador` benchmark group that runs the ptv2 pipeline over a real ~114 MB country extract, downloaded (via curl/wget) to `ecuador-latest.osm.pbf` on first `cargo bench` and reused afterwards; unlike the tiny `test.pbf`, its node count is large enough to reflect real parsing costs.
 - Fixed: `Debug for Parser` panicked on relations without a `name` tag.
 - Internal: dropped the redundant `RwLock` around the parallel work-index `AtomicUsize` (the atomic is already thread-safe), removing needless lock contention.
 - Refactor: extracter the three near-identical PBF collect passes (relations/ways/nodes) into a shared `collect_from_pbf` scaffold that handles the worker threads, blob dispatch and reduce, leaving each pass to supply only its per-blob processing.
 - Changed: `Parser::get_relation_from_id` now takes `&self` instead of consuming the `Parser`.
 - Changed: filter string is now parsed once into conditions instead of being re-parsed for every relation and way.
 - Changed: merged the near-identical `filter_relation` and `filter_way` into a single `matches_conditions` helper.
 - Refactored: extracted the shared close-linestring loop from `Relation::flatten_ways` and `Way::flatten_ways` into a `close_if_needed` helper.
 - Refactored: deduplicated the parallel worker/reduce scaffold; `get_areas` and `par_map` now share the private `par_map_indexed` helper (no behavior change).
 - Refactored: deduplicated the triplicated node-building code (relation ways, relation stops, way nodes) into a shared `build_nodes` helper.
 - Refactored: extracted the duplicated osm metadata extraction from the relations and ways passes into a single `info_map` helper (no behavior change).

## v2.2.0

Added filtering by negation

 - Added: Filtering accepts negation with `!` before the key.
 - Fixed: new_ptv2 was not getting the public transport relations.

## v2.1.0

Added minor features

 - Added: Filtering accepts multiple valid values separated by commas.
 - Added: Also returning osm_type (r/w/n) together with osm_id in the JSON.
 - Fixed: JSON output is now valid JSON.

## v2.0.0

Added generic filtering

 - Added new CLI
 - Added parameter to filter with any key=value of osm tags
 - Added: Parser::get_areas(tolerance)
 - Modified: struct relation::AdministrativeArea to relation::Area

## v1.3.0 (unreleased)

Added Administrative areas parsing

 - Added: struct relation::AdministrativeArea
 - Added: Parser::get_administrative_areas()
 - Added: Parser::new_aa()

## v1.2.2

Maintenance fix

 - Fixed issue when osm data is buggy. Relation without ways

## v1.2.0

Added info HashMap to expose public transport relation metadata

 - Added: info HashMap attribute to PublicTransport struct

## v1.1.0

Added status struct to know if the parser applied workarounds

 - Added: struct parse_status::ParseStatus
 - Added: parse_status attribute to PublicTransport struct

## v1.0.0

First functional version.

 - Added: struct relation::PublicTransport
 - Added: struct relation::Relation
 - Added: struct Parser
 - Added: struct ParserRelationIterator
