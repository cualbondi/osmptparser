## v7.2.0.post1

Bindings only, still osmptparser v7.2.0: less memory and time reading the results, no change to what is parsed.

 - Changed: the lists of a `PublicTransportSet` (`routes`, `route_masters`, `stop_areas`, `stations`, `stop_area_groups`), `stops` and `members` are handed to Python on the first read and the same list is returned on the next ones. Before, every read copied the Rust data again (`pt_set.stop_areas` cloned every stop area), and the objects were held twice once Python kept them. Treat the lists as read-only, or copy before changing them: a change is now seen by the next read.
 - Unchanged: `tags`, `info`, `geometry`, `checker` and `converter` are still built on every read. Keeping them was measured and costs more memory than it saves time.

## v7.2.0

Upgrade to [osmptparser v7.2.0](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md): a roundabout listed whole in a route is driven only from the node the route enters it by to the node it leaves it by, with no gap joined. New workaround `cut_roundabouts` and converter check `roundabouts_cut`, a warning for each time the route goes through such a roundabout.

## v7.1.0

Upgrade to [osmptparser v7.1.0](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md): `recommended_tags` of stop areas accepts any `ref:*` (like `ref:IFOPT`) as the `ref`, except with `strict_2011`.

## v7.0.0

Upgrade to [osmptparser v7.0.0](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md). Breaking release.

 - Changed **(breaking)**: `questioned` is replaced by `drift` (`'relaxed'` or `'contradicted'`) in the checks and issues of the reports: where the checker drifts from the 2011 PTv2 proposal, see [ptv2-drift.md](https://github.com/cualbondi/osmptparser/blob/master/ptv2-drift.md).
 - Changed **(breaking)**: station `area_or_building` no longer runs (`skipped`, reason `contradicted`), and a route `name` that is not `<ref>: <from> => <to>` is no longer reported.
 - Added: `options={'check': {'strict_2011': True}}` judges by the 2011 proposal alone.

## v6.1.2

Upgrade to [osmptparser v6.1.2](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md): `recommended_tags` of stop areas is one `warning` when neither `name` nor `ref` is set; when only one of them is, the other is reported as `info`.

No wheel for macOS on Apple Silicon in this release: pip builds it from the sdist, which needs Rust.

## v6.1.1

Upgrade to [osmptparser v6.1.1](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md): parse nameless PTv2 routes, mark missing `name` as questioned info, and drop the `via`-in-`name` subcheck.

## v6.1.0

Upgrade to [osmptparser v6.1.0](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md): anchor closed loops at the first stop and expose `way_order`.

 - Added: `PublicTransport.way_order` exposing the itinerary way IDs in the order the converter walked them to build `geometry`.
 - Fixed: closed-loop route geometries are anchored at the first stop rather than an arbitrary splice point.

## v6.0.0

Normalized PTv2 output with linked relations: upgrade to [osmptparser v6.0.0](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md).

 - Added: `Parser.get_public_transport_set()` returning `PublicTransportSet` (`routes`, `route_masters`, `stop_areas`, `stations`, `stop_area_groups`), where each linked entity is parsed and checked once.
 - Added: `RouteMaster`, `StopArea`, `Station`, `StopAreaGroup`, and `Member` classes; `PublicTransport.route_master_ids` and `PublicTransport.stop_area_ids`.
 - Added: 22 new checker rules (6 on `RouteMaster`, 7 on `StopArea`, 4 on `Station`, 4 on `StopAreaGroup`, plus `route_multiple_masters` on routes; 59 checks total).
 - Unchanged: `Parser.get_public_transports()` and `Parser.get_areas(gap)` keep their existing return types.

## v5.1.0

Upgrade to [osmptparser v5.1.0](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md).

 - Added: `schedule_tags` checker rule (`info` when `opening_hours`/`interval`/`interval:conditional` are missing; `warning` when `interval`, `interval:conditional` or `duration` has invalid OSM duration syntax).

## v5.0.1

Bugfix: upgrade to [osmptparser v5.0.1](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md).

 - Fixed: `gaps_joined` no longer emits 0 m warnings (or duplicates the shared node) when joined pieces share an endpoint node.

## v5.0.0

PTv2 checker, converter report and options: upgrade to [osmptparser v5.0.0](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md). Breaking release.

 - Changed **(breaking)**: `get_public_transports()` lost its `gap` argument. The gap is the option `convert.workarounds.join_gaps.max_gap_m` (default 150) given to `Parser.new_ptv2(path, options=...)`.
 - Changed **(breaking)**: `PublicTransport.status` is removed; `PublicTransport.converter` replaces it. Converter checks keep the v4 `code`: 0 is every check `ok`, 103 is `sorted` and `gaps_joined` both `warning`, 501 is `broken` with status `error`.
 - Added: `PublicTransport.checker`, a report of 36 checks of the relation against Public Transport v2 (tags, members, stops, ways), and `PublicTransport.converter`, a report of the workarounds needed to build the linestring. Both are dicts with `checks` and `issues`, or `None` when switched off.
 - Added: `options` argument of `Parser.new_ptv2` (dict or JSON string): the `route=*` `modes` loaded, the checks that run and their thresholds, the workarounds the converter may use and their thresholds. An invalid option raises `ValueError`.
 - Added: OSM JSON and OSM XML files are read next to `.pbf`.
 - Changed **(breaking)**: a parser built with a custom filter, `Parser(path, filter)`, takes no options, so its `get_public_transports()` converts with the defaults (150 m gap).
 - Unchanged: areas (`get_areas(gap)`, `Area.status`).

## v4.3.1

Performance fix: upgrade to [osmptparser v4.3.1](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md).

 - Fixed: eliminate quadratic `Vec<Node>` cloning and prune redundant retries on large `Broken` PTv2 relations (full France parsing drops from >5h to ~3m with identical parse statuses).

## v4.3.0

More routes parsed instead of `Broken`: upgrade to [osmptparser v4.3.0](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md).

 - Changed: `get_public_transports(gap)` parses more routes that were `Broken` (501): loops listed apart from the route are spliced in, the sort is tried from every piece, and dead ends listed once are driven out and back (never along a one-way street).
 - Changed: gaps are joined only when no line exists without joining, and then between chains of ways that share a node, so some lines and their 102/103 statuses change.
 - Added: `status.code` 104 (one small way removed), 105 (one small disconnected group removed) and 106 (ways listed twice kept once), used when nothing else gives a line.
 - Changed: the geometry is reversed when most of its one-way length goes against the ways (not for rail routes).

## v4.2.0

Route itineraries by member role: upgrade to [osmptparser v4.2.0](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md).

 - Changed: `get_public_transports(gap)` builds the route geometry only from the way members whose role is part of the itinerary (`''`, `forward`, `backward`, `hail_and_ride`). Way members with role `platform*` / `stop*` (platform areas or lines beside the road, stop ways) are no longer chained in, so routes that came out `Broken` (501) or `Joined` (102) with zig-zags to the platforms now parse as `Ok`. `stops` are unchanged.
 - Changed: when the greedy sort from the first way member leaves the chain in pieces (first member in the middle of the route), the sort is retried from a way with a free endpoint, giving `Sorted` (101) instead of `Broken`.
 - Added: `areas.pbf` fixture gets a `platform` way member on route 400 and an out-of-order route 500, with a test for both.

## v4.1.1

Bugfix: upgrade to [osmptparser v4.1.1](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md).

 - Fixed: `Parser.new_aa`, `Parser.new_ptv2` and `Parser(path, filter)` could stop reading a .pbf file partway through without an error, so `get_areas` / `get_public_transports` returned only part of the file (or nothing). Whole files are read now.

## v4.1.0

Deterministic output order: upgrade to [osmptparser v4.1.0](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md).

 - Changed: `get_public_transports(gap)` and `get_areas(gap)` return their results sorted by osm id (relations first, then standalone ways for `get_areas`), the same order on every run and for any `num_threads`. Before, the order depended on which worker thread finished first.

## v4.0.0

Areas: upgrade to [osmptparser v4.0.0](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md), which assembles areas as real multipolygons and keeps relation member roles.

 - Added: `Parser.get_areas(gap)` returns a list of `Area` for the relations matching the filter (`Parser.new_aa`, or any `Parser(path, filter)`) plus the standalone closed ways matching it.
 - Added: `Area` class: `id`, `id_type` (`'r'` relation / `'w'` way), `tags`, `info`, `geometry` (list of polygons, each a list of closed `(lon, lat)` rings, first ring outer, rest holes; `[]` when broken), `status` (`ParseStatus`), `repr()`.
 - Added: `Node.role`, the osm relation member role of a stop (`'stop'`, `'platform'`, ...), also shown in `repr()`.
 - Added: `areas.pbf` test fixture and tests for `get_areas`, `Node.role` and the missing-file error of `new_aa`.
 - Unchanged: `Parser.new_ptv2`, `Parser.new_aa`, `Parser(path, filter)`, `get_public_transports(gap)` and the `PublicTransport` / `ParseStatus` attributes.

## v3.0.0

Upgrade to [osmptparser v3.0.0](https://github.com/cualbondi/osmptparser/blob/master/CHANGELOG.md) (faster, bugfixes). The Python API is unchanged: `Parser.new_ptv2`, `Parser.new_aa`, `Parser(path, filter)`, `get_public_transports(gap)`, and the `PublicTransport` / `Node` / `ParseStatus` attributes keep the same names and values.

 - Changed: built on osmptparser 3.0.0. Progress logging to stderr is now silent unless the `OSMSM_VERBOSE` env var is set.
 - Changed: a missing or unreadable `.pbf` raises `FileNotFoundError` / `OSError` instead of aborting the interpreter with a Rust panic.
 - Changed: wheels are now [abi3](https://docs.python.org/3/c-api/stable.html) (`cp39-abi3`), so one wheel per platform works on every CPython >= 3.9 (previously only a cp312 wheel was published).
 - Added: `pyosmptparser.__version__`.
 - Added: `repr()` for `PublicTransport`, `Node` and `ParseStatus`.
 - Added: GitHub Actions workflow that builds Linux (glibc + musl, x86_64 + aarch64), macOS and Windows wheels plus the sdist, runs the tests, and publishes to PyPI on `v*` tags.
 - Internal: pyo3 0.22 -> 0.27, Rust edition 2021.

## v2.2.0

 - Upgrade to osmptparser 2.2.0 and latest maturin.

## v1.2.2

 - Upgrade to osmptparser 1.2.2 and maturin.

## v1.2.0

 - Added `info` field to expose public transport osm metadata.

## v1.1.0

 - Added `ParseStatus` to `PublicTransport`.

## v1.0.0

 - Initial release.
