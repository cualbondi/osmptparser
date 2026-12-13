# Benchmark

This page compares the time and memory that osmptparser v5 and four other OpenStreetMap public transport checkers need to check every route in the same data.

![Wall time to check every public transport route, per tool and dataset](docs/benchmark/benchmark.svg)

On these datasets osmptparser is the fastest of the five tools. The tools do not run the same checks and do not read the same input, so read [What the numbers do not show](#what-the-numbers-do-not-show) before you quote a ratio.

## Tools

| Tool | Version | What ran |
|---|---|---|
| [osmptparser](https://github.com/cualbondi/osmptparser) | v5.0.0, release build of this branch | `osmptparser <pbf> -p`: default options, checker and converter, GeoJSON written to a file |
| [JOSM validator](https://josm.openstreetmap.de/) | JOSM 19700, OpenJDK 17.0.21 | The `PublicTransportRouteTest` and `RelationChecker` tests, on every relation |
| [PTNA](https://github.com/osm-ToniE/ptna) | commit `d7d174a` (2026-12-09), Perl 5.34 | `ptna-routes.pl` with the checks listed in [Commands](#commands), without a routes CSV |
| [pt_assistant](https://github.com/JOSM/pt_assistant) | plugin version 916, commit `e1338e4`, on JOSM 19700 | `PTAssistantValidatorTest`, on every relation |
| [Osmose](https://github.com/osm-fr/osmose-backend) | backend commit `f8a06d6` (2026-12-05), PostgreSQL 18.6, PostGIS 3.6, Docker | The `osmosis_relation_public_transport` analyser |

## Datasets

All datasets come from the Geofabrik Argentina extract with data up to 2026-12-11T21:21:20Z. The three cities are bounding-box extracts made with `osmium extract -s smart -S types=any`.

| Dataset | PBF MB | PBF nodes | PBF ways | PBF relations | Routes parsed by osmptparser | Route extract XML MB | Extract nodes | Extract ways | Extract relations |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| La Plata | 4.4 | 401,758 | 63,922 | 1,210 | 274 | 7.6 | 22,797 | 5,018 | 299 |
| Rosario | 6.9 | 574,481 | 121,564 | 3,741 | 160 | 12.2 | 29,457 | 7,379 | 242 |
| Córdoba | 7.9 | 683,901 | 140,306 | 1,760 | 316 | 25.9 | 105,780 | 15,099 | 328 |
| Argentina | 438.6 | 60,811,194 | 6,087,661 | 89,874 | 4,068 | 187.3 | 634,403 | 112,242 | 4,976 |

Bounding boxes (west, south, east, north): La Plata `-58.20,-35.05,-57.80,-34.80`, Rosario `-60.80,-33.05,-60.55,-32.85`, Córdoba `-64.35,-31.55,-64.05,-31.28`.

## Method

- **Machine:** 8 vCPU Intel Xeon, 31 GB RAM, Ubuntu 22.04, Linux 6.8.
- **One process at a time:** every run started after the previous one ended, and nothing else ran on the machine.
- **Three runs:** each tool ran three times per dataset. Tables show the median. [Raw runs](#raw-runs) lists every run.
- **Measurement:** `/usr/bin/time` gives wall time, user plus system CPU time and peak resident set size of the process.
- **Input:** each tool read the input format it supports:
  - osmptparser read the PBF.
  - PTNA, the JOSM validator and pt_assistant read an OSM XML extract of the route and route_master relations with their members, made with `osmium tags-filter`. The time to make it is in [Input preparation](#input-preparation), not in the main table.
  - Osmose imported the whole PBF into PostGIS. The import time is in [Input preparation](#input-preparation), not in the main table.
- **JOSM and pt_assistant:** JOSM has no command that runs only chosen validator tests, so a 60-line Java harness loads the XML with JOSM's `OsmReader` and calls the tests directly, without the GUI. The time includes JVM start and loading the file. The JVM ran with `-Xmx16g`.

## Results

### Wall time

Seconds, median of three runs.

| Tool | La Plata | Rosario | Córdoba | Argentina |
|---|---:|---:|---:|---:|
| osmptparser v5 | 0.10 | 0.11 | 0.24 | 2.86 |
| osmptparser v5, wasm in Chrome | 0.45 | 0.63 | 2.42 | 14.3 |
| JOSM validator | 2.10 | 2.20 | 2.66 | 10.4 |
| PTNA | 3.96 | 5.23 | 13.1 | 96.5 |
| pt_assistant | 7.61 | 6.93 | 71.0 | n/a |
| Osmose | 30.0 | 71.9 | 497 | 1,830 |

The wasm row is the browser build in headless Chrome, reading the same XML route extract as PTNA and JOSM on one thread. It is the median of six `ptv2` calls and excludes starting the browser and fetching the file; see [In the browser](#in-the-browser).

The same medians as a multiple of the osmptparser time:

| Tool | La Plata | Rosario | Córdoba | Argentina |
|---|---:|---:|---:|---:|
| osmptparser v5 | 1.0× | 1.0× | 1.0× | 1.0× |
| osmptparser v5, wasm in Chrome | 4.5× | 5.7× | 10× | 5.0× |
| JOSM validator | 21× | 20× | 11× | 3.6× |
| PTNA | 40× | 48× | 54× | 34× |
| pt_assistant | 76× | 63× | 296× | n/a |
| Osmose | 300× | 654× | 2,073× | 640× |

### CPU time

User plus system seconds, median of three runs. osmptparser and the JVM use several cores, so their CPU time is higher than their wall time. PTNA uses one core.

![CPU time per tool and dataset](docs/benchmark/benchmark-cpu.svg)

| Tool | La Plata | Rosario | Córdoba | Argentina |
|---|---:|---:|---:|---:|
| osmptparser v5 | 0.43 | 0.50 | 1.17 | 16.7 |
| JOSM validator | 8.20 | 8.24 | 9.30 | 25.1 |
| PTNA | 3.96 | 5.22 | 13.1 | 96.5 |
| pt_assistant | 14.8 | 14.6 | 80.7 | n/a |

Osmose does its work inside PostgreSQL containers, so `/usr/bin/time` only saw the Docker client. Its CPU time and memory were not measured.

### Peak memory

Peak resident set size in MB, median of three runs.

![Peak memory per tool and dataset](docs/benchmark/benchmark-memory.svg)

| Tool | La Plata | Rosario | Córdoba | Argentina |
|---|---:|---:|---:|---:|
| osmptparser v5 | 36 | 52 | 87 | 544 |
| JOSM validator | 340 | 355 | 578 | 1,400 |
| PTNA | 143 | 159 | 339 | 2,245 |
| pt_assistant | 508 | 445 | 602 | n/a |

### Routes per second

![Routes checked per second, per tool and dataset](docs/benchmark/benchmark-throughput.svg)

### Input preparation

Wall seconds, one run each.

| Step | La Plata | Rosario | Córdoba | Argentina |
|---|---:|---:|---:|---:|
| `osmium tags-filter` to OSM XML (PTNA, JOSM, pt_assistant) | 1.41 | 1.57 | 1.66 | 5.55 |
| Osmose PostGIS import | 30.2 | 44.4 | 53.7 | 2,886 |

The Osmose import of a city failed at its last step, which records the data timestamp from a `state.txt` file that a local extract does not have. The tables were already loaded and the analyser ran on them. The Argentina import completed.

### End to end

Wall seconds from the PBF to the result: the median check time plus the preparation that the tool needs.

![End-to-end wall time per tool and dataset](docs/benchmark/benchmark-end-to-end.svg)

| Tool | La Plata | Rosario | Córdoba | Argentina |
|---|---:|---:|---:|---:|
| osmptparser v5 | 0.10 | 0.11 | 0.24 | 2.86 |
| osmptparser v5, wasm in Chrome | 1.86 | 2.20 | 4.08 | 19.9 |
| JOSM validator | 3.51 | 3.77 | 4.32 | 15.9 |
| PTNA | 5.37 | 6.80 | 14.7 | 102 |
| pt_assistant | 9.02 | 8.50 | 72.7 | n/a |
| Osmose | 60.2 | 116 | 551 | 4,716 |

The wasm row adds the `osmium tags-filter` time, because the browser build read that XML extract.

### Findings reported

The number of findings each tool reported. The tools check different things and count differently, so these numbers describe output volume, not accuracy. Nobody verified whether each finding is correct.

| Tool | La Plata | Rosario | Córdoba | Argentina |
|---|---:|---:|---:|---:|
| osmptparser | 1,058 | 286 | 1,030 | 12,795 |
| JOSM validator | 329 | 243 | 334 | 5,271 |
| PTNA | 1,279 | 60 | 765 | 10,812 |
| pt_assistant | 1,001 | 271 | 531 | n/a |
| Osmose | 856 | 419 | 3,372 | n/a |

- **osmptparser:** checks with status `warning` or `error`. One check counts once per route, however many members it concerns. These counts are from the current branch (36 checks), not from the v5.0.0 build (27 checks) that the time and memory tables measured.
- **JOSM validator:** errors of the two tests. `RelationChecker` reports "Route scheme is unspecified" on nearly every route, also on routes that have `public_transport:version=2`: it does so when no relation preset matches, and the harness does not load JOSM's presets.
- **PTNA:** lines in the issues column of the HTML report.
- **pt_assistant:** errors of the validator test.
- **Osmose:** `<error>` elements in the analyser's XML result. The Argentina result file was not kept.

osmptparser checker results per dataset, by the `category` of the check (`ptv2`: the rule is in the PTv2 proposal, `custom`: it is not) and its status. Each route gets 18 PTv2 checks and 18 custom checks.

| Dataset | Routes | PTv2 `error` | PTv2 `warning` | PTv2 `info` | Custom `error` | Custom `warning` | Custom `info` |
|---|---:|---:|---:|---:|---:|---:|---:|
| La Plata | 274 | 18 | 789 | 0 | 0 | 251 | 593 |
| Rosario | 160 | 27 | 245 | 0 | 0 | 14 | 244 |
| Córdoba | 316 | 12 | 988 | 0 | 0 | 30 | 950 |
| Argentina | 4,068 | 405 | 9,797 | 0 | 55 | 2,538 | 8,345 |

| Dataset | Routes | Routes with an error | Routes with warnings only | Routes with neither | Checks `ok` | Checks `skipped` |
|---|---:|---:|---:|---:|---:|---:|
| La Plata | 274 | 18 | 256 | 0 | 7,954 | 259 |
| Rosario | 160 | 27 | 133 | 0 | 5,200 | 30 |
| Córdoba | 316 | 11 | 305 | 0 | 8,752 | 644 |
| Argentina | 4,068 | 399 | 3,471 | 198 | 119,164 | 6,144 |

The native CLI gives the same counts on the PBF and on the XML route extract of the three cities. The browser build runs the same checker code; its counts were not compared.

## In the browser

The WebAssembly build (`wasm-pack build --release --target web`) ran in headless Chrome 156 on the same OSM XML route extracts that PTNA and JOSM read. The page fetches the file, then calls `ptv2(text, "")` three times. The time is the `ptv2` call alone, measured with `performance.now()`: it excludes loading the module (about 10 ms), fetching the file, and `JSON.parse` of the result. Each dataset ran in three fresh browser profiles.

For reference, the native CLI read the same XML file with 8 threads and with `--cpus 1`, timed from process start to exit. The browser build always uses one thread.

![Wall time of the browser build against the native CLI on the same XML input](docs/benchmark/benchmark-browser.svg)

| Dataset | Routes | XML MB | Native, 8 threads s | Native, 1 thread s | Chrome wasm, first call s | Chrome wasm, later calls s | `JSON.parse` s | Output MB | wasm memory MB | Native peak RSS MB |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| La Plata | 274 | 7.6 | 0.18 | 0.35 | 0.63 | 0.45 | 0.04 | 6.2 | 73 | 77 |
| Rosario | 160 | 12.2 | 0.27 | 0.44 | 0.79 | 0.63 | 0.03 | 6.8 | 97 | 126 |
| Córdoba | 316 | 25.9 | 0.58 | 1.29 | 2.62 | 2.42 | 0.12 | 20.8 | 198 | 236 |
| Argentina | 4,068 | 187.3 | 4.29 | 9.52 | 15.6 | 14.3 | 0.82 | 157.9 | 1,750 | 1,760 |

- **First call:** the first `ptv2` call in a page, while Chrome is still optimizing the module. Median of three pages.
- **Later calls:** the second and third calls. Median of six.
- **wasm memory:** the size of the module's linear memory after the calls, which never shrinks. It does not include the input and output strings held by JavaScript.

The browser build is about 1.5 to 2 times slower than the native build on one thread. A page that checks one edited route calls `ptv2` with a few hundred elements, not a city, so these are upper bounds for that use.

## What the numbers do not show

- **Different checks.** Each tool has its own rule set. Osmose's analyser runs spatial SQL that the others do not, and PTNA is built to compare routes with a list of expected lines, which this benchmark did not give it.
- **Different input.** osmptparser read the whole PBF. Three tools read a pre-filtered extract, which is less work for them. Osmose read a database.
- **More work in osmptparser.** Its time includes building the route geometry and writing GeoJSON, which no other tool does.
- **Batch use only.** JOSM and pt_assistant are editor tools meant for one area or route at a time. The harness measures their tests, not the editor.
- **One run for Osmose on Argentina.** The analyser took 1,830 s, so it ran once.
- **Run-to-run spread.** pt_assistant on Córdoba ranged from 62 to 79 s. For osmptparser on the cities, the 0.01 s resolution of `/usr/bin/time` is about 10% of the value.

## Runs that did not finish

- **pt_assistant on Argentina:** stopped after 25 minutes without a result. A stack dump showed it in `PTStop.findPotentialStopPositions`, which scans the nodes of the dataset for each stop.
- **PTNA on Germany:** on a route extract of the Geofabrik Germany PBF (4.9 GB), the Linux out-of-memory killer stopped PTNA at about 29 GB.
- **Germany for the other tools:** not run. osmptparser alone took 134 to 145 s over three runs with 8.3 GB peak memory for 59,768 routes.

## Commands

`$C` is a dataset name.

```sh
# City extract
osmium extract -b $BBOX -s smart -S types=any argentina-latest.osm.pbf -o $C.pbf

# osmptparser
osmptparser $C.pbf -p > $C.json

# Route extract for PTNA, JOSM validator and pt_assistant
osmium tags-filter $C.pbf r/route=bus,tram,train,subway,light_rail,monorail,trolleybus r/route_master -o $C-pt.osm

# PTNA
perl -I ptna/modules ptna/bin/ptna-routes.pl --v --title=AR --check-access --check-bus-stop \
  --check-name-relaxed --check-stop-position --check-sequence --check-version --check-way-type \
  --check-motorway-link --check-platform --check-roundabouts --check-service-type \
  --osm-xml-file=$C-pt.osm > $C-ptna.html

# JOSM validator (pt) and pt_assistant (pta), through the harness
java -Djava.awt.headless=true -Xmx16g -cp .:josm-tested.jar:pt_assistant.jar Bench $C-pt.osm pt 1800
java -Djava.awt.headless=true -Xmx16g -cp .:josm-tested.jar:pt_assistant.jar Bench $C-pt.osm pta 1800

# Osmose: import, then the analyser
docker compose run --rm backend ./osmose_run.py --country=$C --skip-upload --no-clean --skip-download --skip-analyser
docker compose run --rm backend ./osmose_run.py --country=$C --skip-upload --no-clean --skip-init \
  --analyser=osmosis_relation_public_transport
```

For Osmose, each dataset was added to `osmose_config.py` as a country with projection EPSG:32720.

## Raw runs

The wasm rows are the second and third `ptv2` calls of each of the three browser pages.

| Dataset | Tool | Run | Wall s | CPU s (user + sys) | Peak RSS MB |
|---|---:|---:|---:|---:|---:|
| La Plata | osmptparser v5 | 1 | 0.10 | 0.43 | 36 |
| La Plata | osmptparser v5 | 2 | 0.10 | 0.45 | 36 |
| La Plata | osmptparser v5 | 3 | 0.09 | 0.43 | 36 |
| La Plata | osmptparser v5, wasm in Chrome | 1 | 0.44 | n/a | n/a |
| La Plata | osmptparser v5, wasm in Chrome | 2 | 0.44 | n/a | n/a |
| La Plata | osmptparser v5, wasm in Chrome | 3 | 0.45 | n/a | n/a |
| La Plata | osmptparser v5, wasm in Chrome | 4 | 0.45 | n/a | n/a |
| La Plata | osmptparser v5, wasm in Chrome | 5 | 0.46 | n/a | n/a |
| La Plata | osmptparser v5, wasm in Chrome | 6 | 0.47 | n/a | n/a |
| La Plata | JOSM validator | 1 | 2.10 | 8.09 | 335 |
| La Plata | JOSM validator | 2 | 2.09 | 8.20 | 340 |
| La Plata | JOSM validator | 3 | 2.23 | 8.75 | 347 |
| La Plata | PTNA | 1 | 3.99 | 3.99 | 143 |
| La Plata | PTNA | 2 | 3.91 | 3.91 | 142 |
| La Plata | PTNA | 3 | 3.96 | 3.96 | 143 |
| La Plata | pt_assistant | 1 | 8.71 | 17.2 | 508 |
| La Plata | pt_assistant | 2 | 7.61 | 14.8 | 445 |
| La Plata | pt_assistant | 3 | 7.40 | 13.9 | 522 |
| La Plata | Osmose | 1 | 30.0 | n/a | n/a |
| La Plata | Osmose | 2 | 29.9 | n/a | n/a |
| La Plata | Osmose | 3 | 30.2 | n/a | n/a |
| Rosario | osmptparser v5 | 1 | 0.12 | 0.58 | 51 |
| Rosario | osmptparser v5 | 2 | 0.11 | 0.50 | 52 |
| Rosario | osmptparser v5 | 3 | 0.10 | 0.47 | 52 |
| Rosario | osmptparser v5, wasm in Chrome | 1 | 0.63 | n/a | n/a |
| Rosario | osmptparser v5, wasm in Chrome | 2 | 0.62 | n/a | n/a |
| Rosario | osmptparser v5, wasm in Chrome | 3 | 0.64 | n/a | n/a |
| Rosario | osmptparser v5, wasm in Chrome | 4 | 0.62 | n/a | n/a |
| Rosario | osmptparser v5, wasm in Chrome | 5 | 0.63 | n/a | n/a |
| Rosario | osmptparser v5, wasm in Chrome | 6 | 0.63 | n/a | n/a |
| Rosario | JOSM validator | 1 | 2.24 | 8.35 | 356 |
| Rosario | JOSM validator | 2 | 2.11 | 7.90 | 355 |
| Rosario | JOSM validator | 3 | 2.20 | 8.24 | 354 |
| Rosario | PTNA | 1 | 5.23 | 5.22 | 160 |
| Rosario | PTNA | 2 | 5.08 | 5.08 | 159 |
| Rosario | PTNA | 3 | 5.23 | 5.23 | 159 |
| Rosario | pt_assistant | 1 | 6.11 | 13.5 | 409 |
| Rosario | pt_assistant | 2 | 6.93 | 14.6 | 445 |
| Rosario | pt_assistant | 3 | 7.64 | 15.8 | 446 |
| Rosario | Osmose | 1 | 71.9 | n/a | n/a |
| Rosario | Osmose | 2 | 72.7 | n/a | n/a |
| Rosario | Osmose | 3 | 68.7 | n/a | n/a |
| Córdoba | osmptparser v5 | 1 | 0.24 | 1.22 | 88 |
| Córdoba | osmptparser v5 | 2 | 0.23 | 1.14 | 87 |
| Córdoba | osmptparser v5 | 3 | 0.24 | 1.17 | 87 |
| Córdoba | osmptparser v5, wasm in Chrome | 1 | 2.38 | n/a | n/a |
| Córdoba | osmptparser v5, wasm in Chrome | 2 | 2.37 | n/a | n/a |
| Córdoba | osmptparser v5, wasm in Chrome | 3 | 2.66 | n/a | n/a |
| Córdoba | osmptparser v5, wasm in Chrome | 4 | 2.38 | n/a | n/a |
| Córdoba | osmptparser v5, wasm in Chrome | 5 | 2.45 | n/a | n/a |
| Córdoba | osmptparser v5, wasm in Chrome | 6 | 2.58 | n/a | n/a |
| Córdoba | JOSM validator | 1 | 2.64 | 9.30 | 581 |
| Córdoba | JOSM validator | 2 | 2.66 | 9.29 | 578 |
| Córdoba | JOSM validator | 3 | 2.71 | 9.66 | 573 |
| Córdoba | PTNA | 1 | 13.6 | 13.6 | 344 |
| Córdoba | PTNA | 2 | 13.1 | 13.1 | 339 |
| Córdoba | PTNA | 3 | 12.9 | 12.8 | 339 |
| Córdoba | pt_assistant | 1 | 61.6 | 71.2 | 602 |
| Córdoba | pt_assistant | 2 | 71.0 | 80.7 | 599 |
| Córdoba | pt_assistant | 3 | 78.8 | 88.8 | 625 |
| Córdoba | Osmose | 1 | 510 | n/a | n/a |
| Córdoba | Osmose | 2 | 486 | n/a | n/a |
| Córdoba | Osmose | 3 | 497 | n/a | n/a |
| Argentina | osmptparser v5 | 1 | 3.70 | 20.9 | 530 |
| Argentina | osmptparser v5 | 2 | 2.83 | 16.7 | 544 |
| Argentina | osmptparser v5 | 3 | 2.86 | 16.7 | 545 |
| Argentina | osmptparser v5, wasm in Chrome | 1 | 14.3 | n/a | n/a |
| Argentina | osmptparser v5, wasm in Chrome | 2 | 13.8 | n/a | n/a |
| Argentina | osmptparser v5, wasm in Chrome | 3 | 14.5 | n/a | n/a |
| Argentina | osmptparser v5, wasm in Chrome | 4 | 14.7 | n/a | n/a |
| Argentina | osmptparser v5, wasm in Chrome | 5 | 14.3 | n/a | n/a |
| Argentina | osmptparser v5, wasm in Chrome | 6 | 14.2 | n/a | n/a |
| Argentina | JOSM validator | 1 | 9.57 | 22.4 | 1,400 |
| Argentina | JOSM validator | 2 | 12.8 | 33.5 | 1,406 |
| Argentina | JOSM validator | 3 | 10.4 | 25.1 | 1,400 |
| Argentina | PTNA | 1 | 93.3 | 93.3 | 2,280 |
| Argentina | PTNA | 2 | 96.5 | 96.5 | 2,245 |
| Argentina | PTNA | 3 | 103 | 103 | 2,245 |
| Argentina | Osmose | 1 | 1,830 | n/a | n/a |

## Comparison of checks

This section is not a result of the benchmark runs. It is a static comparison of the rules of each tool, made by reading the source of the versions in [Tools](#tools): which checks each tool has, and how many of them osmptparser also has. It includes checks that never fired on the benchmark datasets.

A check of a tool is one message type in its source: a PTNA message key, an Osmose class, or a JOSM or pt_assistant error code.

Every check is in one of two categories, the same two that osmptparser reports in `category` (see the README):

- **PTv2:** the rule is in the [PTv2 proposal](https://wiki.openstreetmap.org/wiki/Proposal:Public_Transport).
- **Custom:** it is not. It comes from another wiki page or from the tool itself.

A check of another tool takes the category of the osmptparser check that implements it. A check that osmptparser does not implement was put in a category by reading the proposal.

| | Meaning | Counts as implemented |
|---|---|---|
| ✔️ | osmptparser has the same rule | yes |
| ≈ | osmptparser has the rule with a different scope or threshold; the row says how | yes |
| ❌ | osmptparser does not have it; the row says why | no |

The symbols are a judgement made by reading the source. They are not measured.

### Compatibility

The number of checks of each tool per category, and how many of them osmptparser implements.

| Tool | PTv2 checks | PTv2 implemented | Custom checks | Custom implemented | All checks | All implemented | Of which ≈ |
|---|---:|---:|---:|---:|---:|---:|---:|
| osmptparser | 18 | | 18 | | 36 | | |
| JOSM validator | 8 | **8/8 (100%)** | 5 | **3/5 (60%)** | 13 | **11/13 (85%)** | 4 |
| pt_assistant | 9 | **8/9 (89%)** | 12 | **7/12 (58%)** | 21 | **15/21 (71%)** | 1 |
| Osmose | 6 | **5/6 (83%)** | 6 | **6/6 (100%)** | 12 | **11/12 (92%)** | 5 |
| PTNA | 60 | **54/60 (90%)** | 127 | **46/127 (36%)** | 187 | **100/187 (53%)** | 10 |

Most of the PTNA custom checks that osmptparser lacks are not about one route: they compare with a list of expected routes, check tag syntax, `gtfs:*` tags, the route_master or `route_ref` on stops.

### Details

#### JOSM validator: PTv2 checks (8/8 (100%) implemented)

| | Check | osmptparser check, or why not |
|---|---|---|
| ✔️ | 3601 Route relation contains a forward/backward/alternate role | `member_roles` |
| ✔️ | 3603 Stop position not part of route | `stops_on_ways` |
| ✔️ | 1701 Role is not among expected values | `member_roles` |
| ✔️ | 1709 Type of relation member with role does not match accepted types | `member_types` |
| ✔️ | 1711 Relation is empty | `has_ways`, `has_stops` |
| ≈ | 1704/1705 Number of roles too high / too low | `has_ways`, `has_stops`; only the PTv2 minimum (at least one way, two stops); JOSM counts each role against its preset |
| ≈ | 1706 Role missing | `has_stops`; only for stops; JOSM takes the required roles from its preset |
| ≈ | 1708 Role of relation member does not match template expression | `member_roles`, `stop_tags`; for PTv2 routes; JOSM does it for every relation preset |

#### JOSM validator: custom checks (3/5 (60%) implemented)

| | Check | osmptparser check, or why not |
|---|---|---|
| ✔️ | 3602 Route relation contains a gap | `ways_connected`, `ways_sorted` |
| ✔️ | 1707 Route scheme is unspecified. Add public_transport:version | `version_tag` |
| ≈ | 1707 Relation type is unknown | `required_tags`; osmptparser only loads `type=route` relations of the configured modes; a relation of another type is not a route |
| ❌ | 1702 Empty role found when expecting one of ... | not applicable: an empty role is the itinerary in PTv2 |
| ❌ | 1710 Relations build circular dependencies | not added: generic OSM validation, a route has no relation itinerary members |

#### pt_assistant: PTv2 checks (8/9 (89%) implemented)

| | Check | osmptparser check, or why not |
|---|---|---|
| ✔️ | 37002 The first/last stop of the route does not match the first/last way | `route_ends_at_stops` |
| ✔️ | 37010 Route gap can be closed by a trivial fix | `ways_sorted`; the fix itself is an editor action |
| ✔️ | 37011 Route contains a gap that can be fixed by sorting | `ways_sorted`; the converter reports `sorted` |
| ✔️ | 37012 Route gaps can decrease by sorting members | `ways_sorted`, `ways_connected` |
| ✔️ | 37041 Route should start and end with a stop_position | `route_ends_at_stops`, `has_stops` |
| ✔️ | 37043 Relation member roles | `member_roles`, `member_types` |
| ✔️ | 37051 Stop_position is not part of a way | `stops_on_ways` |
| ✔️ | 37053 Stop not served | `stops_on_ways` |
| ❌ | 37062/37063 Stop area relation has no stop position / no platform | not added: a check of stop_area relations, same reason |

#### pt_assistant: custom checks (7/12 (58%) implemented)

| | Check | osmptparser check, or why not |
|---|---|---|
| ✔️ | 37001 The name of the first/last stop does not match the from/to tag | `from_to_names` |
| ✔️ | 37021 Route type does not match the type of the road it passes on | `way_types`, `way_access`, `way_suitable` |
| ✔️ | 37022 Road is under construction | `way_types` |
| ✔️ | 37031 Route passes a oneway road in the wrong direction | `oneway_direction` |
| ✔️ | 37042 First or last way needs to be split | `ways_end_at_stops`, `route_ends_at_stops` |
| ✔️ | 37052 Platform should not be part of a way | `platforms_off_ways` |
| ≈ | 37054 Problem in the route segment (stop-by-stop) | `ways_connected`, `ways_sorted`, `oneway_direction`, `stops_order`; pt_assistant reports the broken segment between two stops; osmptparser reports the cause on the whole route |
| ❌ | 37061 Stop position or platform is not part of a stop area relation | not added: needs more than the route: `public_transport=stop_area` relations, which osmptparser does not load. Off by default in pt_assistant (`pt_assistant.stop-area-tests`) |
| ❌ | 37064 Route relations of stop position and platform in a stop area differ | not added: same reason |
| ❌ | 37065 Route ref (`route_ref`) of the stop does not match the routes | not added: needs more than the route: all the routes that serve the stop |
| ❌ | 37070-37072 GPX itinerary and stops | out of scope: compares with a GPX track loaded in the editor |
| ❌ | 37073-37075 GTFS stops missing, extra or in another order | out of scope: compares with a GTFS feed loaded in the editor |

#### Osmose: PTv2 checks (5/6 (83%) implemented)

| | Check | osmptparser check, or why not |
|---|---|---|
| ✔️ | 4: Public transport relation route not in route_master relation | `route_master` |
| ✔️ | 9: The stop is not part of a way | `stops_on_ways` |
| ≈ | 7: The stop_position is not part of a way | `stops_on_ways`; when the stop is a member of the route |
| ≈ | 10: Stop position without platform nor bus stop | `stop_platform_pairs`, `stop_platform_pairs_near`; within a route; Osmose looks for any platform near any stop position of the database, member of a route or not |
| ≈ | 11: The stops may not be in the right order | `platforms_order`; less strict than Osmose on purpose: Osmose projects each platform on the nearest point of the whole route, so it flags platforms of routes that drive a street out and back; osmptparser reports a platform only when it is wrong on every pass |
| ❌ | 3: Non route relation member in route_master relation | not added: a check of the route_master relation itself; osmptparser reports per route. All 123 are one relation in Córdoba |

#### Osmose: custom checks (6/6 (100%) implemented)

| | Check | osmptparser check, or why not |
|---|---|---|
| ✔️ | 1: The track of this route contains gaps | `ways_connected` |
| ✔️ | 2: The stop or platform is too far from the track of this route | `stops_near_route` |
| ✔️ | 5: network, operator, ref, colour tag should be the same on route and route_master relations | `route_master_tags` |
| ✔️ | 8: The platform is part of a way, it should have the role stop | `platforms_off_ways` |
| ≈ | 6: The bus stop is part of a way, it should have public_transport=stop_position tag | `platforms_off_ways`, `stop_tags`; when the node is a member of the route; Osmose scans every `highway=bus_stop` node of the database |
| ≈ | 12: The platform is not on the right side of the road | `platforms_side`; less strict than Osmose on purpose: Osmose projects each platform on the nearest point of the whole route, so it flags platforms of routes that drive a street out and back; osmptparser reports a platform only when it is wrong on every pass |

#### PTNA: PTv2 checks (54/60 (90%) implemented)

| | Check | osmptparser check, or why not |
|---|---|---|
| ✔️ | `name.not_set` | `recommended_tags` |
| ✔️ | `network.not_set` | `recommended_tags` |
| ✔️ | `ptv2.empty_role_no_pt` | `member_roles`, `member_types`, `stop_tags` |
| ✔️ | `ptv2.empty_role_platform` | `member_roles`, `member_types`, `stop_tags` |
| ✔️ | `ptv2.empty_role_stop` | `member_roles`, `member_types`, `stop_tags` |
| ✔️ | `ptv2.empty_role_stop_relation` | `member_roles`, `member_types`, `stop_tags` |
| ✔️ | `ptv2.empty_role_stop_way` | `member_roles`, `member_types`, `stop_tags` |
| ✔️ | `ptv2.empty_role_unknown_pt` | `member_roles`, `member_types`, `stop_tags` |
| ✔️ | `ptv2.first_stop_not_first` | `route_ends_at_stops`, `stops_order` |
| ✔️ | `ptv2.last_stop_not_last` | `route_ends_at_stops`, `stops_order` |
| ✔️ | `ptv2.missing_yes_on_pt` | `platform_mode`, `stop_mode`; `stop_mode` for stop positions, `platform_mode` for platforms |
| ✔️ | `ptv2.no_stop_no_platform` | `has_stops` |
| ✔️ | `ptv2.no_stop_on_first_way` | `route_ends_at_stops`, `stops_order` |
| ✔️ | `ptv2.no_stop_on_last_way` | `route_ends_at_stops`, `stops_order` |
| ✔️ | `ptv2.one_platform` | `has_stops` |
| ✔️ | `ptv2.one_stop` | `has_stops` |
| ✔️ | `ptv2.role_pt_mismatch` | `member_roles`, `member_types`, `stop_tags` |
| ✔️ | `ptv2.role_pt_unset` | `member_roles`, `member_types`, `stop_tags` |
| ✔️ | `ptv2.role_pt_unset_but_set` | `member_roles`, `member_types`, `stop_tags` |
| ✔️ | `ptv2.role_suggest_platform` | `member_roles`, `member_types`, `stop_tags` |
| ✔️ | `ptv2.role_suggest_stop` | `member_roles`, `member_types`, `stop_tags` |
| ✔️ | `ptv2.stop_not_part_of_way` | `stops_on_ways` |
| ✔️ | `ptv2.wrong_order` | `member_order` |
| ✔️ | `ptv2.wrong_role` | `member_roles`, `member_types`, `stop_tags` |
| ✔️ | `ref.not_set` | `recommended_tags` |
| ✔️ | `rel.type_not_route` | `required_tags` |
| ✔️ | `rel.type_not_set` | `required_tags` |
| ✔️ | `route.has_relations` | `member_types` |
| ✔️ | `route.no_stops` | `has_stops` |
| ✔️ | `route.not_in_master` | `route_master` |
| ✔️ | `route.one_stop` | `has_stops` |
| ✔️ | `route.tag_not_set` | `recommended_tags` |
| ✔️ | `ptv2.from_not_set` | `recommended_tags` |
| ✔️ | `ptv2.name_deprecated_arrow` | `name_format` |
| ✔️ | `ptv2.name_deprecated_bidir_arrow` | `name_format` |
| ✔️ | `ptv2.name_form_required` | `name_format` |
| ✔️ | `ptv2.name_form_similar` | `name_format` |
| ✔️ | `ptv2.name_from_differs` | `name_format` |
| ✔️ | `ptv2.name_from_mismatch` | `name_format` |
| ✔️ | `ptv2.name_lacks_value` | `name_format` |
| ✔️ | `ptv2.name_multi_arrow_no_via` | `name_format` |
| ✔️ | `ptv2.name_no_via_but_via_set` | `name_format` |
| ✔️ | `ptv2.name_to_differs` | `name_format` |
| ✔️ | `ptv2.name_to_mismatch` | `name_format` |
| ✔️ | `ptv2.no_platform` | `has_stops` |
| ✔️ | `ptv2.no_stop` | `has_stops` |
| ✔️ | `ptv2.ref_not_in_name` | `name_format` |
| ✔️ | `ptv2.to_not_set` | `recommended_tags` |
| ✔️ | `ptv2.via_name_fewer` | `name_format` |
| ✔️ | `ptv2.via_name_more` | `name_format` |
| ✔️ | `ptv2.via_part_differs` | `name_format` |
| ✔️ | `ptv2.via_part_mismatch` | `name_format` |
| ≈ | `route.no_ways` | `has_ways`; a route of a single way is not reported: it is valid |
| ≈ | `route.one_way` | `has_ways`; a route of a single way is not reported: it is valid |
| ❌ | `master.has_nodes` | not added: a check of the route_master relation itself; osmptparser reports per route and has no report to put it in |
| ❌ | `master.has_relations` | not added: a check of the route_master relation itself; osmptparser reports per route and has no report to put it in |
| ❌ | `master.has_ways` | not added: a check of the route_master relation itself; osmptparser reports per route and has no report to put it in |
| ❌ | `master.members_with_role` | not added: a check of the route_master relation itself; osmptparser reports per route and has no report to put it in |
| ❌ | `master.members_with_role_list` | not added: a check of the route_master relation itself; osmptparser reports per route and has no report to put it in |
| ❌ | `master.no_routes` | not added: a check of the route_master relation itself; osmptparser reports per route and has no report to put it in |

#### PTNA: custom checks (46/127 (36%) implemented)

| | Check | osmptparser check, or why not |
|---|---|---|
| ✔️ | `access.barrier` | `way_barriers` |
| ✔️ | `access.way_no_yes` | `way_suitable`; reason `access_value` |
| ✔️ | `network.differs_from_master` | `route_master_tags`; `network`, `operator`, `ref`, `colour`, and `route` against `route_master` |
| ✔️ | `operator.differs_from_master` | `route_master_tags`; `network`, `operator`, `ref`, `colour`, and `route` against `route_master` |
| ✔️ | `ptv2.end_not_near_last` | `ways_end_near_platforms` |
| ✔️ | `ptv2.first_node_exit_only` | `entry_exit_roles` |
| ✔️ | `ptv2.first_node_not_first_stop` | `ways_end_at_stops`, `route_ends_at_stops` |
| ✔️ | `ptv2.first_node_not_stop` | `ways_end_at_stops`, `route_ends_at_stops` |
| ✔️ | `ptv2.first_node_oneway_exit_only` | `entry_exit_roles` |
| ✔️ | `ptv2.first_oneway_no_exit` | `entry_exit_roles` |
| ✔️ | `ptv2.gap_in_route` | `ways_connected`, `ways_sorted` |
| ✔️ | `ptv2.last_node_entry_only` | `entry_exit_roles` |
| ✔️ | `ptv2.last_node_not_last_stop` | `ways_end_at_stops`, `route_ends_at_stops` |
| ✔️ | `ptv2.last_node_not_stop` | `ways_end_at_stops`, `route_ends_at_stops` |
| ✔️ | `ptv2.last_node_oneway_entry_only` | `entry_exit_roles` |
| ✔️ | `ptv2.oneway_wrong_direction` | `oneway_direction` |
| ✔️ | `ptv2.platform_part_of_way` | `platforms_off_ways` |
| ✔️ | `ptv2.start_not_near_first` | `ways_end_near_platforms` |
| ✔️ | `ptv2.version_invalid` | `version_tag` |
| ✔️ | `ptv2.version_not_2` | `version_tag` |
| ✔️ | `ptv2.way_after_last_stop` | `ways_end_at_stops`, `route_ends_at_stops` |
| ✔️ | `ptv2.way_before_first_stop` | `ways_end_at_stops`, `route_ends_at_stops` |
| ✔️ | `ptv2.wrong_role_first_platform` | `entry_exit_roles` |
| ✔️ | `ptv2.wrong_role_first_stop` | `entry_exit_roles` |
| ✔️ | `ptv2.wrong_role_last_platform` | `entry_exit_roles` |
| ✔️ | `ptv2.wrong_role_last_stop` | `entry_exit_roles` |
| ✔️ | `ptv2.wrong_way_type` | `way_types` |
| ✔️ | `route.network_differs_master` | `route_master_tags`; `network`, `operator`, `ref`, `colour`, and `route` against `route_master` |
| ✔️ | `route.operator_differs_master` | `route_master_tags`; `network`, `operator`, `ref`, `colour`, and `route` against `route_master` |
| ✔️ | `route.type_differs_master` | `route_master_tags`; `network`, `operator`, `ref`, `colour`, and `route` against `route_master` |
| ✔️ | `route.type_not_fit_master` | `route_master_tags`; `network`, `operator`, `ref`, `colour`, and `route` against `route_master` |
| ✔️ | `tag.differs_from_master` | `route_master_tags`; `network`, `operator`, `ref`, `colour`, and `route` against `route_master` |
| ✔️ | `ptv2.from_differs_platform` | `from_to_names` |
| ✔️ | `ptv2.from_mismatch_platform` | `from_to_names` |
| ✔️ | `ptv2.to_differs_platform` | `from_to_names` |
| ✔️ | `ptv2.to_mismatch_platform` | `from_to_names` |
| ✔️ | `route.suspicious_construction` | `way_types` |
| ✔️ | `route.way_type` | `way_suitable`; reasons `highway` and `service` |
| ≈ | `access.way_designated` | `way_access`; PTNA also reads `motorcar`, `:conditional` and lane tags |
| ≈ | `access.way_no_psv` | `way_access`; PTNA also reads `motorcar`, `:conditional` and lane tags |
| ≈ | `ptv2.roundtrip_not_same_stops` | `roundtrip`; same rule (same first and last stop); PTNA also measures how far apart the two ends are |
| ≈ | `ptv2.roundtrip_same_stops` | `roundtrip`; same rule (same first and last stop); PTNA also measures how far apart the two ends are |
| ≈ | `ptv2.roundtrip_yes_far` | `roundtrip`; same rule (same first and last stop); PTNA also measures how far apart the two ends are |
| ≈ | `route.bus_stop_on_way` | `platforms_off_ways`, `stop_tags`; reported when the node is a member of the route; PTNA looks at every `highway=bus_stop` node of the ways |
| ≈ | `ptv2.roundtrip_unset_same_stops` | `roundtrip`; same rule (same first and last stop); PTNA also measures how far apart the two ends are |
| ≈ | `ptv2.roundtrip_yes_near` | `roundtrip`; same rule (same first and last stop); PTNA also measures how far apart the two ends are |
| ❌ | `note.tag_value` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
| ❌ | `note.tag_url` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
| ❌ | `access.platform` | not added: access tags of platforms, 0 findings; a pedestrian rule, not a route rule |
| ❌ | `access.platform_foot` | not added: access tags of platforms, 0 findings; a pedestrian rule, not a route rule |
| ❌ | `access.platform_school_bus` | not added: access tags of platforms, 0 findings; a pedestrian rule, not a route rule |
| ❌ | `access.way_busway` | not added: tagging advice for `busway`, `:lanes` and school buses; no finding on the three cities and no rule in the PTv2 proposal |
| ❌ | `access.way_psv_included` | not added: tagging advice for `busway`, `:lanes` and school buses; no finding on the three cities and no rule in the PTv2 proposal |
| ❌ | `access.way_school` | not added: tagging advice for `busway`, `:lanes` and school buses; no finding on the three cities and no rule in the PTv2 proposal |
| ❌ | `access.way_suspicious_lanes` | not added: tagging advice for `busway`, `:lanes` and school buses; no finding on the three cities and no rule in the PTv2 proposal |
| ❌ | `access.way_suspicious_psv` | not added: tagging advice for `busway`, `:lanes` and school buses; no finding on the three cities and no rule in the PTv2 proposal |
| ❌ | `colour.missing_hash` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
| ❌ | `colour.unknown_value` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
| ❌ | `data.insufficient_nodes` | not applicable: PTNA reports members missing from its download; osmptparser reads the file it is given and skips the checks that need missing ways |
| ❌ | `data.insufficient_relations` | not applicable: PTNA reports members missing from its download; osmptparser reads the file it is given and skips the checks that need missing ways |
| ❌ | `data.insufficient_relations_dist` | not applicable: PTNA reports members missing from its download; osmptparser reads the file it is given and skips the checks that need missing ways |
| ❌ | `data.insufficient_ways` | not applicable: PTNA reports members missing from its download; osmptparser reads the file it is given and skips the checks that need missing ways |
| ❌ | `data.skipped_incomplete` | not applicable: PTNA reports members missing from its download; osmptparser reads the file it is given and skips the checks that need missing ways |
| ❌ | `date.not_exists` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
| ❌ | `gtfs.deprecated_key` | not added: syntax of `gtfs:*` tags; needs a list of the expected routes (PTNA CSV or GTFS) to be useful |
| ❌ | `gtfs.invalid_feed_code` | not added: syntax of `gtfs:*` tags; needs a list of the expected routes (PTNA CSV or GTFS) to be useful |
| ❌ | `gtfs.invalid_key` | not added: syntax of `gtfs:*` tags; needs a list of the expected routes (PTNA CSV or GTFS) to be useful |
| ❌ | `gtfs.key_has_feed_suffix` | not added: syntax of `gtfs:*` tags; needs a list of the expected routes (PTNA CSV or GTFS) to be useful |
| ❌ | `gtfs.mixed_feed_suffix` | not added: syntax of `gtfs:*` tags; needs a list of the expected routes (PTNA CSV or GTFS) to be useful |
| ❌ | `gtfs.orphaned_key` | not added: syntax of `gtfs:*` tags; needs a list of the expected routes (PTNA CSV or GTFS) to be useful |
| ❌ | `gtfs.problem` | not added: syntax of `gtfs:*` tags; needs a list of the expected routes (PTNA CSV or GTFS) to be useful |
| ❌ | `master.fewer_routes` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `master.more_routes` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `master.multiple` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `master.no_ref_in_data` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `master.other_section_ref` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `master.other_section_unknown_ref` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `master.ref_mismatch` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `operator.irrelevant_value` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
| ❌ | `ptv2.motorway_link_no_motorway` | not added: PTNA asks for roundabouts to be split at the entry and exit and for a motorway after a motorway_link; the wiki accepts a whole roundabout as a member, and `ways_sorted` already reports a roundabout that does not connect |
| ❌ | `ptv2.roundabout_twice` | not added: PTNA asks for roundabouts to be split at the entry and exit and for a motorway after a motorway_link; the wiki accepts a whole roundabout as a member, and `ways_sorted` already reports a roundabout that does not connect |
| ❌ | `ptv2.tag_undefined_for_route` | not added: `roundtrip`/`interval` style tags PTNA considers undefined; 0 findings |
| ❌ | `ptv2.way_into_roundabout` | not added: PTNA asks for roundabouts to be split at the entry and exit and for a motorway after a motorway_link; the wiki accepts a whole roundabout as a member, and `ways_sorted` already reports a roundabout that does not connect |
| ❌ | `route.in_multiple_masters` | not added: needs more than the route: the other routes of the file |
| ❌ | `route.multiple_no_master` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `route.multiple_no_ptv2` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `route.multiple_not_in_master` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `route.no_master` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `route.no_ref_in_data` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `route.not_in_data` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `route.other_section_ref` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `route.ref_mismatch` | out of scope: needs a list of the expected routes (PTNA CSV or GTFS) |
| ❌ | `route.value_irrelevant` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
| ❌ | `stop_ref.lacks_route_ref` | not added: `route_ref` on stops; needs more than the route: all the routes that serve a stop |
| ❌ | `tag.empty_value` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
| ❌ | `tag.identical_to_other_route` | not added: needs more than the route: the other routes of the file |
| ❌ | `tag.matches_other_route` | not added: needs more than the route: the other routes of the file |
| ❌ | `tag.not_set_but_on_master` | not added: PTv2 lets a route inherit a tag from its route_master, so a tag on only one of them is not an error |
| ❌ | `tag.set_but_not_on_master` | not added: PTv2 lets a route inherit a tag from its route_master, so a tag on only one of them is not an error |
| ❌ | `date.not_iso8601` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
| ❌ | `network.irrelevant_value` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
| ❌ | `network.long_form_set` | out of scope: compares `network` with the network PTNA was configured for |
| ❌ | `network.matches_long_form` | out of scope: compares `network` with the network PTNA was configured for |
| ❌ | `network.part_of_master` | out of scope: compares `network` with the network PTNA was configured for |
| ❌ | `network.part_of_master_value` | out of scope: compares `network` with the network PTNA was configured for |
| ❌ | `network.should_be_long` | out of scope: compares `network` with the network PTNA was configured for |
| ❌ | `network.should_be_short` | out of scope: compares `network` with the network PTNA was configured for |
| ❌ | `note.network_equal` | out of scope: compares `network` with the network PTNA was configured for |
| ❌ | `note.network_long_equal` | out of scope: compares `network` with the network PTNA was configured for |
| ❌ | `note.network_similar` | out of scope: compares `network` with the network PTNA was configured for |
| ❌ | `ptv2.name_identical_other` | not added: needs more than the route: the other routes of the file |
| ❌ | `ptv2.roundabout_partial` | not added: PTNA asks for roundabouts to be split at the entry and exit and for a motorway after a motorway_link; the wiki accepts a whole roundabout as a member, and `ways_sorted` already reports a roundabout that does not connect |
| ❌ | `ptv2.via_few_platforms` | not added: asks that every `via` value is the name of a platform; `via` is free text on the wiki and the notes are off in PTNA unless requested |
| ❌ | `ptv2.via_few_platforms_n` | not added: asks that every `via` value is the name of a platform; `via` is free text on the wiki and the notes are off in PTNA unless requested |
| ❌ | `ptv2.via_part_multi_platform` | not added: asks that every `via` value is the name of a platform; `via` is free text on the wiki and the notes are off in PTNA unless requested |
| ❌ | `ptv2.via_part_no_platform` | not added: asks that every `via` value is the name of a platform; `via` is free text on the wiki and the notes are off in PTNA unless requested |
| ❌ | `route.see_conditional` | not added: only a pointer to PTNA's table of `:conditional` tags; it says nothing is wrong |
| ❌ | `stop_ref.comma_separator` | not added: `route_ref` on stops; needs more than the route: all the routes that serve a stop |
| ❌ | `stop_ref.delete` | not added: `route_ref` on stops; needs more than the route: all the routes that serve a stop |
| ❌ | `stop_ref.replace` | not added: `route_ref` on stops; needs more than the route: all the routes that serve a stop |
| ❌ | `stop_ref.represents_stop_add` | not added: `route_ref` on stops; needs more than the route: all the routes that serve a stop |
| ❌ | `stop_ref.represents_stop_create` | not added: `route_ref` on stops; needs more than the route: all the routes that serve a stop |
| ❌ | `tag.comma_separator` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
| ❌ | `tag.line_reserved` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
| ❌ | `tag.missing_alternatives` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
| ❌ | `tag.problematic_char_key` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
| ❌ | `tag.whitespace_in_key` | not added: generic tag syntax (colour, dates, separators, URLs), not about PTv2; a tag linter does this |
