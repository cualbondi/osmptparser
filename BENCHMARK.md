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
| osmptparser v5 | 541 | 111 | 676 | 6,688 |
| JOSM validator | 329 | 243 | 334 | 5,271 |
| PTNA | 1,279 | 60 | 765 | 10,812 |
| pt_assistant | 1,001 | 271 | 531 | n/a |
| Osmose | 856 | 419 | 3,372 | n/a |

- **osmptparser:** checks with status `warning` or `error`. One check counts once per route, however many members it concerns.
- **JOSM validator:** errors of the two tests. `RelationChecker` reports nearly every route.
- **PTNA:** lines in the issues column of the HTML report.
- **pt_assistant:** errors of the validator test.
- **Osmose:** `<error>` elements in the analyser's XML result. The Argentina result file was not kept.

osmptparser checker results per dataset:

| Dataset | Routes | Routes with an error | Routes with warnings only | Routes with neither | Checks `ok` | `info` | `warning` | `error` | `skipped` |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| La Plata | 274 | 18 | 249 | 7 | 6,530 | 99 | 523 | 18 | 228 |
| Rosario | 160 | 27 | 43 | 90 | 4,022 | 181 | 78 | 33 | 6 |
| Córdoba | 316 | 29 | 287 | 0 | 7,211 | 486 | 641 | 35 | 159 |
| Argentina | 4,068 | 671 | 2,419 | 978 | 96,321 | 3,872 | 5,866 | 822 | 2,955 |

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
