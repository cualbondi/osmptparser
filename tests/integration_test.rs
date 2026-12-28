use osmptparser::{
    Area, JoinGaps, Options, OsmType, ParseStatus, Parser, PublicTransport, Report, Status,
};

/// default options, joining gaps of up to `gap` meters
fn options(gap: f64) -> Options {
    let mut options = Options::default();
    options.convert.as_mut().unwrap().workarounds.join_gaps = Some(JoinGaps { max_gap_m: gap });
    options
}

fn ptv2(pbf: &str, cpus: usize, gap: f64) -> Parser {
    Parser::new_ptv2(pbf, cpus, &options(gap)).unwrap()
}

fn status(report: &Report, check: &str) -> Status {
    report.check(check).unwrap().status.clone()
}

/// the v4 parse status code of a converter report (see the README)
fn v4_code(pt: &PublicTransport) -> u64 {
    let converter = pt.converter.as_ref().unwrap();
    let applied = |check: &str| matches!(status(converter, check), Status::Warning | Status::Error);
    let reordered = applied("sorted") || applied("loops_spliced") || applied("spurs_driven_back");
    match () {
        _ if applied("broken") => 501,
        _ if applied("duplicates_removed") => 106,
        _ if applied("group_removed") => 105,
        _ if applied("way_removed") => 104,
        _ if applied("gaps_joined") && reordered => 103,
        _ if applied("gaps_joined") => 102,
        _ if reordered => 101,
        _ => 0,
    }
}

#[test]
fn get_public_transports() {
    let parser = ptv2("tests/test.pbf", 1, 1500.0);
    let ptsvec = parser.get_public_transports();
    let mut pts = ptsvec.iter().collect::<Vec<_>>();
    pts.sort_by_key(|a| a.id);
    assert_eq!(pts.len(), 2);
    assert_eq!(pts[0].id, 85965);
    assert_eq!(pts[0].tags["name"], "Trolebus Quitumbe => La Y");
    assert_eq!(pts[0].info["version"], "226");
    assert_eq!(pts[0].info["timestamp"], "1552883955");
    assert_eq!(pts[0].stops.len(), 31);
    assert_eq!(pts[1].id, 2030162);
    assert_eq!(pts[1].tags["name"], "B6 Mapasingue Oeste Ida");
    assert_eq!(pts[1].info["version"], "13");
    assert_eq!(pts[1].info["timestamp"], "1555013271");
    assert_eq!(pts[1].stops.len(), 1);
}

#[test]
fn get_relation_from_id() {
    let parser = ptv2("tests/test.pbf", 1, 150.0);
    let relation = parser.get_relation_from_id(85965).unwrap();
    assert_eq!(relation.id, 85965);
    assert_eq!(relation.tags["name"], "Trolebus Quitumbe => La Y");
    // an id that was not parsed returns None instead of panicking
    assert!(parser.get_relation_from_id(1).is_none());
}

/// pbf coordinates are stored with 1e-7 precision
fn has_point(ring: &[(f64, f64)], p: (f64, f64)) -> bool {
    ring.iter()
        .any(|c| (c.0 - p.0).abs() < 1e-6 && (c.1 - p.1).abs() < 1e-6)
}

fn area(areas: &[Area], id_type: char, id: u64) -> &Area {
    areas
        .iter()
        .find(|a| a.id_type == id_type && a.id == id)
        .unwrap_or_else(|| panic!("area {}{} not found", id_type, id))
}

#[test]
fn get_areas_assembles_multipolygons_from_outer_and_inner_members() {
    let parser = Parser::new_aa("tests/areas.pbf", 1).unwrap();
    let mut areas = parser.get_areas(150.0);
    areas.sort_by_key(|a| (a.id_type, a.id));
    // 3 relations + 1 standalone closed way; the bus route is filtered out
    assert_eq!(
        areas.iter().map(|a| (a.id_type, a.id)).collect::<Vec<_>>(),
        vec![('r', 100), ('r', 200), ('r', 300), ('w', 6)]
    );

    // province: outer ring split in two ways given out of order + one hole
    let province = area(&areas, 'r', 100);
    assert_eq!(province.tags["name"], "Province");
    assert_eq!(province.tags["admin_level"], "4");
    assert_eq!(province.parse_status, ParseStatus::Ok);
    assert_eq!(province.geometry.len(), 1);
    assert_eq!(province.geometry[0].len(), 2);
    let outer = &province.geometry[0][0];
    assert_eq!(outer.len(), 5);
    assert_eq!(outer[0], outer[4]);
    assert!(has_point(outer, (0.0, 0.0)) && has_point(outer, (1.0, 1.0)));
    let hole = &province.geometry[0][1];
    assert_eq!(hole.len(), 5);
    assert!(has_point(hole, (0.4, 0.4)) && has_point(hole, (0.6, 0.6)));

    // town: two closed outer ways -> two polygons
    let town = area(&areas, 'r', 200);
    assert_eq!(town.parse_status, ParseStatus::Ok);
    assert_eq!(town.geometry.len(), 2);
    assert!(town
        .geometry
        .iter()
        .all(|p| p.len() == 1 && p[0].len() == 5));

    // broken: outer way that cannot be closed
    let broken = area(&areas, 'r', 300);
    assert_eq!(broken.parse_status, ParseStatus::Broken);
    assert!(broken.geometry.is_empty());

    // village: standalone closed way tagged as administrative boundary
    let village = area(&areas, 'w', 6);
    assert_eq!(village.tags["name"], "Village");
    assert_eq!(village.parse_status, ParseStatus::Ok);
    assert_eq!(village.geometry.len(), 1);
    assert_eq!(village.geometry[0][0].len(), 5);
}

#[test]
fn relation_members_keep_their_roles() {
    let parser = Parser::new_aa("tests/areas.pbf", 1).unwrap();
    let province = parser.get_relation_from_id(100).unwrap();
    assert_eq!(
        province
            .ways
            .iter()
            .map(|w| (w.id, w.role.as_str()))
            .collect::<Vec<_>>(),
        vec![(2, "outer"), (3, "inner"), (1, "outer")]
    );

    let parser = ptv2("tests/areas.pbf", 1, 150.0);
    let bus = parser.get_relation_from_id(400).unwrap();
    assert_eq!(bus.stops.len(), 1);
    assert_eq!(bus.stops[0].role, "stop");
    assert_eq!(bus.ways[0].role, "platform");
    assert_eq!(bus.ways[1].role, "");
}

#[test]
fn results_are_sorted_by_id_whatever_the_thread_count() {
    let ids = |cpus| {
        Parser::new_aa("tests/areas.pbf", cpus)
            .unwrap()
            .get_areas(150.0)
            .iter()
            .map(|a| (a.id_type, a.id))
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(1), vec![('r', 100), ('r', 200), ('r', 300), ('w', 6)]);
    assert_eq!(ids(1), ids(3));

    let pt_ids = |cpus| {
        ptv2("tests/test.pbf", cpus, 1500.0)
            .get_public_transports()
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(pt_ids(1), vec![85965, 2030162]);
    assert_eq!(pt_ids(1), pt_ids(4));
}

#[test]
fn get_public_transports_skips_platform_way_members() {
    let parser = ptv2("tests/areas.pbf", 1, 500.0);
    let pts = parser.get_public_transports();
    assert_eq!(pts.iter().map(|p| p.id).collect::<Vec<_>>(), vec![400, 500]);

    // route 400: ways 1 + 2 form a closed ring around the province, way 8 is a
    // platform area beside the road and must not be chained in
    let bus = &pts[0];
    assert_eq!(bus.tags["name"], "Bus");
    assert_eq!(v4_code(bus), 0);
    assert_eq!(bus.geometry.len(), 1);
    assert_eq!(bus.geometry[0].len(), 5);
    assert!(!has_point(&bus.geometry[0], (0.4, 0.0001)));
    assert_eq!(bus.stops.len(), 1);
    assert_eq!(bus.stops[0].role, "stop");
    // the platform way is still on the relation with its role
    let relation = parser.get_relation_from_id(400).unwrap();
    assert_eq!(
        relation
            .ways
            .iter()
            .map(|w| (w.id, w.role.as_str()))
            .collect::<Vec<_>>(),
        vec![(8, "platform"), (1, ""), (2, "")]
    );

    // route 500: the first member is in the middle of the chain
    let out_of_order = &pts[1];
    assert_eq!(v4_code(out_of_order), 101);
    assert_eq!(out_of_order.geometry.len(), 1);
    assert_eq!(out_of_order.geometry[0].len(), 6);
    assert!(has_point(&out_of_order.geometry[0], (0.0, 6.0)));
    assert!(has_point(&out_of_order.geometry[0], (0.5, 6.0)));
}

#[test]
fn get_public_transports_joins_the_original_sort_before_the_resort() {
    // r1904069 (bus, Mexico) as of 2026-11: no platform ways, the chain has gaps
    // and only joins in the order given by the greedy sort from the first way;
    // the resort from a free endpoint must not replace it (it came out Broken)
    let parser = ptv2("tests/r1904069.pbf", 1, 500.0);
    let pts = parser.get_public_transports();
    assert_eq!(pts.len(), 1);
    assert_eq!(pts[0].id, 1904069);
    assert_eq!(v4_code(&pts[0]), 103);
    assert_eq!(pts[0].geometry.len(), 1);
}

#[test]
fn get_public_transports_splices_a_loop_listed_apart_from_the_route() {
    // r16408906 (bus, Neuquén) version 19: the turnaround loop at the end of the
    // out-and-back stem near the start is listed after the last way, and 3 ways
    // before the end are missing (a gap within tolerance)
    let parser = ptv2("tests/r16408906.pbf", 1, 500.0);
    let pts = parser.get_public_transports();
    assert_eq!(pts.len(), 1);
    assert_eq!(pts[0].id, 16408906);
    assert_eq!(v4_code(&pts[0]), 103);
    assert_eq!(pts[0].geometry.len(), 1);
}

#[test]
fn get_public_transports_sorts_from_any_piece_when_the_greedy_walk_strands_some() {
    // r5317321 (bus, Línea 9A) version 11: nearest-neighbour sorts from the first
    // way and from the first free endpoint both leave pieces beyond the gap tolerance
    let parser = ptv2("tests/r5317321.pbf", 1, 500.0);
    let pts = parser.get_public_transports();
    assert_eq!(pts.len(), 1);
    assert_eq!(pts[0].id, 5317321);
    assert_eq!(v4_code(&pts[0]), 103);
    assert_eq!(pts[0].geometry.len(), 1);
}

#[test]
fn get_public_transports_drives_a_stem_listed_once_out_and_back() {
    // r15671171 (bus, Línea 4) version 13: the stem to the loop at the far end is
    // listed once, so the route forks where the loop starts
    let parser = ptv2("tests/r15671171.pbf", 1, 500.0);
    let pts = parser.get_public_transports();
    assert_eq!(pts.len(), 1);
    assert_eq!(pts[0].id, 15671171);
    assert_eq!(v4_code(&pts[0]), 101);
    assert_eq!(pts[0].geometry.len(), 1);
}

#[test]
fn get_public_transports_keeps_the_shorter_jumps_when_splicing_a_loop_still_joins_gaps() {
    // r5401980 (bus, line 40, Donostia) version 55: its roundabouts splice in,
    // but the spliced line jumps two 360 m gaps the listed order does not
    let parser = ptv2("tests/r5401980.pbf", 1, 500.0);
    let pts = parser.get_public_transports();
    assert_eq!(pts.len(), 1);
    assert_eq!(pts[0].id, 5401980);
    assert_eq!(v4_code(&pts[0]), 102);
    assert_eq!(pts[0].geometry.len(), 1);
}

#[test]
fn default_options_give_the_geometry_and_status_of_v4_3_1() {
    // tests/v4.3.1.json: what v4.3.1 gave for every fixture with `--gap 150`
    let expected = std::fs::read_to_string("tests/v4.3.1.json").unwrap();
    let expected: serde_json::Value = serde_json::from_str(&expected).unwrap();
    let mut routes = 0;
    for (pbf, expected) in expected.as_object().unwrap() {
        let path = format!("tests/{}", pbf);
        let parser = Parser::new_ptv2(&path, 1, &Options::default()).unwrap();
        let pts = parser.get_public_transports();
        let expected = expected.as_array().unwrap();
        assert_eq!(pts.len(), expected.len(), "{}", pbf);
        for (pt, expected) in pts.iter().zip(expected) {
            assert_eq!(pt.id, expected["id"].as_u64().unwrap());
            assert_eq!(v4_code(pt), expected["code"].as_u64().unwrap(), "{}", pt.id);
            let geometry: Vec<Vec<(f64, f64)>> =
                serde_json::from_value(expected["coordinates"].clone()).unwrap();
            assert_eq!(pt.geometry.len(), geometry.len(), "{}", pt.id);
            for (line, expected) in pt.geometry.iter().zip(&geometry) {
                assert_eq!(line.len(), expected.len(), "{}", pt.id);
                // serde_json reads floats to within one unit in the last place
                let same = |a: f64, b: f64| (a - b).abs() < 1e-12;
                let mut points = line.iter().zip(expected);
                assert!(
                    points.all(|(a, b)| same(a.0, b.0) && same(a.1, b.1)),
                    "{}",
                    pt.id
                );
            }
            routes += 1;
        }
    }
    assert_eq!(routes, 9);
}

#[test]
fn options_from_an_empty_json_are_the_defaults() {
    let from_json = Options::from_json("{}").unwrap();
    assert_eq!(from_json, Options::default());
    assert!(Options::from_json(r#"{"gap": 150}"#).is_err());
}

#[test]
fn modes_are_the_routes_loaded() {
    let ids = |modes: &[&str]| {
        let options = Options {
            modes: modes.iter().map(|m| m.to_string()).collect(),
            ..Options::default()
        };
        let parser = Parser::new_ptv2("tests/test.pbf", 1, &options).unwrap();
        let pts = parser.get_public_transports();
        pts.iter().map(|p| p.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(&["bus"]), vec![2030162]);
    assert_eq!(ids(&["trolleybus"]), vec![85965]);
    assert_eq!(ids(&["ferry"]), Vec::<u64>::new());
}

#[test]
fn relation_members_keep_their_order_across_types() {
    let parser = ptv2("tests/areas.pbf", 1, 150.0);
    let bus = parser.get_relation_from_id(400).unwrap();
    let members: Vec<_> = bus
        .members
        .iter()
        .map(|m| (m.osm_type, m.id, m.role.as_str()))
        .collect();
    assert_eq!(
        members,
        vec![
            (OsmType::Node, 61, "stop"),
            (OsmType::Relation, 200, "platform"),
            (OsmType::Way, 8, "platform"),
            (OsmType::Way, 1, ""),
            (OsmType::Way, 2, ""),
        ]
    );
    // relation 600 is a route_master with the route 400
    assert!(bus.in_route_master);
    assert!(!parser.get_relation_from_id(500).unwrap().in_route_master);
    assert!(parser.get_relation_from_id(600).is_none());
}

#[test]
fn checker_reports_every_check_in_order() {
    let pts = ptv2("tests/areas.pbf", 1, 150.0).get_public_transports();
    let (bus, out_of_order) = (&pts[0], &pts[1]);
    let checker = bus.checker.as_ref().unwrap();
    let ids: Vec<&str> = checker.checks.iter().map(|c| c.check).collect();
    let expected: Vec<&str> = osmptparser::checker::CHECKS.iter().map(|c| c.0).collect();
    assert_eq!(ids, expected);
    assert_eq!(status(checker, "route_master"), Status::Ok);
    assert_eq!(status(checker, "ways_sorted"), Status::Ok);
    assert_eq!(status(checker, "version_tag"), Status::Warning);
    // a stop position and two platforms
    assert_eq!(status(checker, "has_stops"), Status::Ok);

    // the same problem shows on both sides: a checker error and a converter warning
    let checker = out_of_order.checker.as_ref().unwrap();
    assert_eq!(status(checker, "route_master"), Status::Warning);
    assert_eq!(status(checker, "has_stops"), Status::Warning);
    assert_eq!(status(checker, "ways_connected"), Status::Ok);
    assert_eq!(status(checker, "ways_sorted"), Status::Error);
    let reason = Status::Skipped("ways_sorted failed".to_string());
    assert_eq!(status(checker, "stops_order"), reason);
    let converter = out_of_order.converter.as_ref().unwrap();
    assert_eq!(status(converter, "sorted"), Status::Warning);
    assert!(converter.issues_of("sorted").all(|i| i.elements.is_empty()));
}

#[test]
fn converter_reports_the_workarounds_it_needed() {
    let codes = |pt: &PublicTransport| -> Vec<Option<u64>> {
        let converter = pt.converter.as_ref().unwrap();
        converter.checks.iter().map(|c| c.code).collect()
    };
    let code = Some;
    let all = vec![
        code(101),
        code(102),
        code(104),
        code(105),
        code(106),
        None,
        None,
        code(501),
    ];

    // a group of ways is left out
    let pts = ptv2("tests/r16408906.pbf", 1, 150.0).get_public_transports();
    assert_eq!(codes(&pts[0]), all);
    let converter = pts[0].converter.as_ref().unwrap();
    assert_eq!(status(converter, "group_removed"), Status::Warning);
    let removed: Vec<_> = converter.issues_of("group_removed").collect();
    assert_eq!(removed.len(), 1);
    assert!(!removed[0].elements.is_empty());
    assert!(removed[0]
        .elements
        .iter()
        .all(|e| e.osm_type == OsmType::Way));
    assert!(removed[0].data["length_m"].as_f64().unwrap() > 0.0);
    assert!(removed[0].bbox.is_some());

    // gaps are joined: one issue per gap, with the node on each side
    let pts = ptv2("tests/r5401980.pbf", 1, 500.0).get_public_transports();
    let converter = pts[0].converter.as_ref().unwrap();
    assert_eq!(status(converter, "gaps_joined"), Status::Warning);
    let gaps: Vec<_> = converter.issues_of("gaps_joined").collect();
    assert!(!gaps.is_empty());
    for gap in gaps {
        let types: Vec<_> = gap.elements.iter().map(|e| e.osm_type).collect();
        assert_eq!(types, vec![OsmType::Node, OsmType::Node]);
        let distance = gap.data["distance_m"].as_f64().unwrap();
        assert!(distance > 0.0 && distance < 500.0, "{}", distance);
    }

    // a loop is spliced in
    let pts = ptv2("tests/r16408906.pbf", 1, 500.0).get_public_transports();
    let converter = pts[0].converter.as_ref().unwrap();
    assert_eq!(status(converter, "loops_spliced"), Status::Warning);
    let mut loops = converter.issues_of("loops_spliced");
    assert!(loops.all(|i| !i.elements.is_empty()));

    // a stem is driven out and back
    let pts = ptv2("tests/r15671171.pbf", 1, 500.0).get_public_transports();
    let converter = pts[0].converter.as_ref().unwrap();
    assert_eq!(status(converter, "spurs_driven_back"), Status::Warning);
    let spurs: Vec<_> = converter.issues_of("spurs_driven_back").collect();
    assert_eq!(spurs.len(), 1);
    assert!(!spurs[0].elements.is_empty());
    assert!(spurs[0].data["length_m"].as_f64().unwrap() > 0.0);

    // ways listed more than once are used once
    let pts = ptv2("tests/r5317321.pbf", 1, 150.0).get_public_transports();
    let converter = pts[0].converter.as_ref().unwrap();
    assert_eq!(status(converter, "duplicates_removed"), Status::Warning);
    let duplicates: Vec<_> = converter.issues_of("duplicates_removed").collect();
    assert_eq!(duplicates.len(), 1);
    assert!(!duplicates[0].elements.is_empty());

    // no line: an error with the number of disconnected groups, and no coordinates
    let pts = ptv2("tests/test.pbf", 1, 150.0).get_public_transports();
    let converter = pts[0].converter.as_ref().unwrap();
    assert_eq!(status(converter, "broken"), Status::Error);
    let broken: Vec<_> = converter.issues_of("broken").collect();
    assert_eq!(broken.len(), 1);
    assert!(broken[0].elements.is_empty());
    assert!(broken[0].data["components"].as_u64().unwrap() > 1);
    assert!(pts[0].geometry.is_empty());
}

#[test]
fn a_workaround_switched_off_is_skipped_and_not_used() {
    let disabled = Status::Skipped("disabled".to_string());
    let convert = |pbf: &str, workarounds: &str| {
        let json = format!(r#"{{"convert": {{"workarounds": {}}}}}"#, workarounds);
        let options = Options::from_json(&json).unwrap();
        let parser = Parser::new_ptv2(pbf, 1, &options).unwrap();
        parser.get_public_transports().remove(0)
    };

    // r15671171 needs its stem driven back
    let pt = convert("tests/r15671171.pbf", r#"{"drive_back_spurs": false}"#);
    let converter = pt.converter.as_ref().unwrap();
    assert_eq!(status(converter, "spurs_driven_back"), disabled);
    assert_ne!(v4_code(&pt), 101);
    let pt = convert(
        "tests/r15671171.pbf",
        r#"{"drive_back_spurs": {"max_length_share": 0.001}}"#,
    );
    assert_eq!(
        status(pt.converter.as_ref().unwrap(), "spurs_driven_back"),
        Status::Ok
    );

    // r16408906 with a gap of 150 m needs a group of ways left out
    let pt = convert("tests/r16408906.pbf", r#"{"remove_ways": false}"#);
    let converter = pt.converter.as_ref().unwrap();
    assert_eq!(status(converter, "way_removed"), disabled);
    assert_eq!(status(converter, "group_removed"), disabled);
    let pt = convert(
        "tests/r16408906.pbf",
        r#"{"remove_ways": {"max_length_share": 0.0001}}"#,
    );
    assert_eq!(
        status(pt.converter.as_ref().unwrap(), "group_removed"),
        Status::Ok
    );

    // r5317321 needs its duplicates removed
    let pt = convert("tests/r5317321.pbf", r#"{"remove_duplicates": false}"#);
    let converter = pt.converter.as_ref().unwrap();
    assert_eq!(status(converter, "duplicates_removed"), disabled);

    // r5401980 needs gaps joined
    let pt = convert("tests/r5401980.pbf", r#"{"join_gaps": false}"#);
    let converter = pt.converter.as_ref().unwrap();
    assert_eq!(status(converter, "gaps_joined"), disabled);
    assert_eq!(status(converter, "broken"), Status::Error);

    // with every workaround off the ways are only chained as listed
    let off = r#"{"sort": false, "join_gaps": false, "remove_ways": false,
        "remove_duplicates": false, "splice_loops": false, "drive_back_spurs": false}"#;
    let pt = convert("tests/test.pbf", off);
    let converter = pt.converter.as_ref().unwrap();
    for check in &converter.checks[..7] {
        assert_eq!(check.status, disabled, "{}", check.check);
    }
    let options = Options::from_json(&format!(r#"{{"convert": {{"workarounds": {}}}}}"#, off));
    let parser = Parser::new_ptv2("tests/areas.pbf", 1, &options.unwrap()).unwrap();
    let pts = parser.get_public_transports();
    // route 400 is listed in order, route 500 is not
    assert_eq!(v4_code(&pts[0]), 0);
    assert_eq!(pts[0].geometry.len(), 1);
    assert_eq!(v4_code(&pts[1]), 501);
}

#[test]
fn check_and_convert_can_be_switched_off() {
    let run = |json: &str| {
        let options = Options::from_json(json).unwrap();
        let parser = Parser::new_ptv2("tests/areas.pbf", 1, &options).unwrap();
        parser.get_public_transports().remove(0)
    };
    let geojson = |pt: &PublicTransport| -> serde_json::Value {
        serde_json::from_str(&pt.to_geojson()).unwrap()
    };

    let pt = run("{}");
    let json = geojson(&pt);
    let properties = json["properties"].as_object().unwrap();
    assert!(!properties.contains_key("parse_status"));
    assert_eq!(
        properties["checker"]["checks"].as_array().unwrap().len(),
        38
    );
    assert_eq!(
        properties["converter"]["checks"].as_array().unwrap().len(),
        8
    );
    assert_eq!(json["features"][0]["geometry"]["type"], "LineString");
    let issue = &properties["checker"]["issues"][0];
    for key in [
        "check", "group", "category", "severity", "message", "elements", "data",
    ] {
        assert!(issue.get(key).is_some(), "{}", key);
    }

    let pt = run(r#"{"convert": false}"#);
    assert!(pt.converter.is_none() && pt.checker.is_some());
    assert!(pt.geometry.is_empty());
    let json = geojson(&pt);
    assert!(json["properties"].get("converter").is_none());
    assert!(json["features"][0]["geometry"].is_null());
    assert_eq!(json["features"][1]["features"].as_array().unwrap().len(), 1);

    let pt = run(r#"{"check": false}"#);
    assert!(pt.checker.is_none() && pt.converter.is_some());
    assert!(geojson(&pt)["properties"].get("checker").is_none());

    let pt = run(r#"{"check": {"version_tag": false}}"#);
    let checker = pt.checker.as_ref().unwrap();
    let disabled = Status::Skipped("disabled".to_string());
    assert_eq!(status(checker, "version_tag"), disabled);
    assert_eq!(checker.issues_of("version_tag").count(), 0);
}

/// the geojson of every route and of every area matching `filter` in `file`, without the
/// osm metadata: osmium writes zeros to a pbf for the metadata an element does not have
fn geojsons(file: &str, filter: &str) -> Vec<serde_json::Value> {
    let routes = Parser::new_ptv2(file, 2, &Options::default()).unwrap();
    let routes = routes.get_public_transports();
    let areas = Parser::new(file, 2, filter.to_string()).unwrap();
    let areas = areas.get_areas(150.0);
    let routes = routes.iter().map(PublicTransport::to_geojson);
    let geojsons = routes.chain(areas.iter().map(Area::to_geojson));
    geojsons
        .map(|geojson| {
            let mut geojson: serde_json::Value = serde_json::from_str(&geojson).unwrap();
            geojson["properties"]["info"].take();
            geojson
        })
        .collect()
}

#[test]
fn osm_json_and_osm_xml_give_what_the_pbf_gives() {
    for (name, filter) in [("areas", "name"), ("r5317321", "highway")] {
        let pbf = geojsons(&format!("tests/{}.pbf", name), filter);
        assert!(pbf.len() > 1);
        assert_eq!(geojsons(&format!("tests/{}.osm", name), filter), pbf);
        assert_eq!(geojsons(&format!("tests/{}.json", name), filter), pbf);
    }
}

#[test]
fn osm_json_and_osm_xml_are_read_from_text() {
    let xml = std::fs::read_to_string("tests/r5317321.osm").unwrap();
    let json = std::fs::read_to_string("tests/r5317321.json").unwrap();
    let options = Options::default();
    let from_file = Parser::new_ptv2("tests/r5317321.pbf", 1, &options).unwrap();
    let from_file = from_file.get_public_transports();
    for text in [xml, json] {
        let parser = Parser::new_ptv2_from_str(&text, 1, &options).unwrap();
        let routes = parser.get_public_transports();
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].id, 5317321);
        assert_eq!(routes[0].geometry, from_file[0].geometry);
        // the metadata the pbf has, with the timestamp in seconds as there
        assert_eq!(routes[0].info["version"], from_file[0].info["version"]);
        assert_eq!(routes[0].info["timestamp"], from_file[0].info["timestamp"]);
    }
}

fn linked(extension: &str) -> osmptparser::PublicTransportSet {
    let file = format!("tests/linked.{extension}");
    let parser = Parser::new_ptv2(&file, 2, &Options::default()).unwrap();
    parser.get_public_transport_set()
}

/// (check, category, severity) of every issue of the report
fn issues(report: &Option<Report>) -> Vec<(&str, &str, &str)> {
    let issues = report.as_ref().unwrap().issues.iter();
    issues
        .map(|i| (i.check, i.category.unwrap(), i.severity.as_str()))
        .collect()
}

#[test]
fn the_set_has_what_is_linked_to_the_routes_once() {
    let set = linked("pbf");
    let ids = |routes: &[PublicTransport]| routes.iter().map(|r| r.id).collect::<Vec<_>>();
    assert_eq!(ids(&set.routes), vec![1000, 1001, 1002]);
    assert_eq!(set.routes[0].route_master_ids, vec![2000, 2002]);
    assert_eq!(set.routes[0].stop_area_ids, vec![3000]);
    assert_eq!(set.routes[1].stop_area_ids, vec![3000, 3001]);
    assert!(set.routes[2].stop_area_ids.is_empty());

    // the route_master of a mode that is loaded is there even without routes
    let masters: Vec<u64> = set.route_masters.iter().map(|m| m.id).collect();
    assert_eq!(masters, vec![2000, 2001, 2002]);
    assert_eq!(set.route_masters[0].members.len(), 4);

    // the stop area, the station and the group that no route leads to are not loaded
    let areas: Vec<u64> = set.stop_areas.iter().map(|a| a.id).collect();
    assert_eq!(areas, vec![3000, 3001]);
    assert_eq!(set.stop_areas[0].stop_area_group_ids, vec![5000, 5001]);
    let stations: Vec<(char, u64)> = set.stations.iter().map(|s| (s.id_type(), s.id)).collect();
    assert_eq!(
        stations,
        vec![('n', 12), ('r', 4000), ('w', 101), ('w', 102)]
    );
    assert_eq!(set.stop_areas[0].station_ids.len(), 4);
    let groups: Vec<u64> = set.stop_area_groups.iter().map(|g| g.id).collect();
    assert_eq!(groups, vec![5000, 5001]);

    use osmptparser::StationGeometry::{Point, Polygon};
    assert_eq!(set.stations[0].geometry, Point((0.001, 0.0002)));
    let Polygon(rings) = &set.stations[1].geometry else {
        panic!("the multipolygon of two open ways is one polygon");
    };
    assert_eq!(rings[0].len(), 5);
    assert!(matches!(set.stations[2].geometry, Polygon(_)));
    assert_eq!(set.stations[3].geometry, osmptparser::StationGeometry::None);
}

#[test]
fn what_is_linked_is_checked_by_the_proposal_and_the_groups_only_inform() {
    let set = linked("pbf");
    let route = issues(&set.routes[0].checker);
    assert!(route.contains(&("route_multiple_masters", "custom", "warning")));

    assert_eq!(
        issues(&set.route_masters[0].checker),
        vec![
            ("recommended_tags", "ptv2", "warning"),
            ("recommended_tags", "ptv2", "warning"),
            ("recommended_tags", "ptv2", "warning"),
            ("member_types", "ptv2", "error"),
            ("member_relations", "ptv2", "error"),
            ("member_roles", "ptv2", "error"),
        ]
    );
    let no_routes = [("has_routes", "ptv2", "error")];
    assert_eq!(issues(&set.route_masters[1].checker), no_routes);
    // a relation that is not a route is a member
    let not_a_route = [("member_relations", "ptv2", "error")];
    assert_eq!(issues(&set.route_masters[2].checker), not_a_route);

    let inconsistent = [("routes_consistent", "custom", "warning")];
    assert_eq!(issues(&set.stop_areas[0].checker), inconsistent);
    assert_eq!(
        issues(&set.stop_areas[1].checker),
        vec![
            ("required_tags", "ptv2", "error"),
            ("recommended_tags", "ptv2", "warning"),
            ("member_roles", "ptv2", "warning"),
            ("has_stop_position", "ptv2", "warning"),
            ("trivial_stop_area", "ptv2", "warning"),
        ]
    );

    // the building with every tag has nothing to say, the open way has it all
    assert!(issues(&set.stations[2].checker).is_empty());
    let open_way = vec![
        ("recommended_tags", "ptv2", "warning"),
        ("optional_tags", "ptv2", "info"),
        ("optional_tags", "ptv2", "info"),
        ("closed_outline", "ptv2", "error"),
    ];
    assert_eq!(issues(&set.stations[3].checker), open_way);
    // area=yes is only asked for by the 2011 proposal
    let area = set.stations[3].checker.as_ref().unwrap().checks[0].clone();
    assert_eq!(area.check, "area_or_building");
    assert_eq!(area.drift, Some(osmptparser::Drift::Contradicted));
    assert_eq!(area.status.as_str(), "skipped");
    let strict = Options::from_json(r#"{"check": {"strict_2011": true}}"#).unwrap();
    let parser = Parser::new_ptv2("tests/linked.pbf", 2, &strict).unwrap();
    let strict = parser.get_public_transport_set();
    let mut with_area = vec![("area_or_building", "ptv2", "error")];
    with_area.extend(open_way);
    assert_eq!(issues(&strict.stations[3].checker), with_area);
    let area = &strict.stations[3].checker.as_ref().unwrap().issues[0];
    assert_eq!(area.drift, Some(osmptparser::Drift::Contradicted));

    assert!(issues(&set.stop_area_groups[0].checker).is_empty());
    let group = issues(&set.stop_area_groups[1].checker);
    assert_eq!(group.len(), 5);
    for group in &set.stop_area_groups {
        let report = group.checker.as_ref().unwrap();
        assert!(report.checks.iter().all(|c| c.category == Some("custom")));
        assert!(issues(&group.checker)
            .iter()
            .all(|i| i.1 == "custom" && i.2 == "info"));
    }
}

/// the grouped json of the set without the osm metadata, which osmium fills with zeros
fn grouped(set: &osmptparser::PublicTransportSet) -> serde_json::Value {
    use osmptparser::{Format, Layout};
    let text = set.to_text(Layout::Grouped, Format::Json).unwrap();
    let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
    for objects in json.as_object_mut().unwrap().values_mut() {
        for object in objects.as_array_mut().unwrap() {
            if object.get("properties").is_some() {
                object["properties"]["info"].take();
            } else {
                object["info"].take();
            }
        }
    }
    json
}

#[test]
fn the_set_of_osm_json_and_osm_xml_is_the_one_of_the_pbf() {
    let pbf = grouped(&linked("pbf"));
    assert_eq!(pbf["stations"].as_array().unwrap().len(), 4);
    assert_eq!(grouped(&linked("osm")), pbf);
    assert_eq!(grouped(&linked("json")), pbf);
}

#[test]
fn every_layout_and_format_has_the_same_objects() {
    use osmptparser::{Format, Layout};
    use serde_json::Value;
    let set = linked("pbf");
    let kinds = [
        ("routes", "route"),
        ("route_masters", "route_master"),
        ("stop_areas", "stop_area"),
        ("stations", "station"),
        ("stop_area_groups", "stop_area_group"),
    ];
    let text = set.to_text(Layout::Grouped, Format::Json).unwrap();
    let grouped: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(grouped.as_object().unwrap().len(), kinds.len());
    // what the flat layout and ndjson have: every object with its kind
    let mut flat = Vec::new();
    for (name, kind) in kinds {
        for object in grouped[name].as_array().unwrap() {
            let mut with_kind = serde_json::Map::new();
            with_kind.insert("kind".to_string(), kind.into());
            with_kind.extend(object.as_object().unwrap().clone());
            flat.push(Value::Object(with_kind));
        }
    }
    assert_eq!(flat.len(), 14);

    let text = set.to_text(Layout::Flat, Format::Json).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap(),
        Value::Array(flat.clone())
    );
    for layout in [Layout::Grouped, Layout::Flat] {
        let text = set.to_text(layout, Format::Ndjson).unwrap();
        let lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
        assert_eq!(lines.collect::<Vec<Value>>(), flat);
    }
    // the threads of the cli write what one writes
    let mut threaded = Vec::new();
    set.write(&mut threaded, Layout::Flat, Format::Json, 4)
        .unwrap();
    assert_eq!(String::from_utf8(threaded).unwrap(), text_of(&set));

    let msgpack = set.to_msgpack(Layout::Grouped);
    assert!(msgpack.len() < serde_json::to_vec(&grouped).unwrap().len());
    assert_eq!(rmp_serde::from_slice::<Value>(&msgpack).unwrap(), grouped);
    let msgpack = set.to_msgpack(Layout::Flat);
    let mut objects = Vec::new();
    let mut rest = msgpack.as_slice();
    while !rest.is_empty() {
        objects.push(rmp_serde::from_read::<_, Value>(&mut rest).unwrap());
    }
    assert_eq!(objects, flat);

    assert!(set.to_text(Layout::Grouped, Format::Sqlite).is_err());
}

fn text_of(set: &osmptparser::PublicTransportSet) -> String {
    use osmptparser::{Format, Layout};
    set.to_text(Layout::Flat, Format::Json).unwrap()
}

#[cfg(feature = "sqlite")]
#[test]
fn sqlite_has_a_table_for_each_kind_and_for_each_link() {
    let set = linked("pbf");
    let path = std::env::temp_dir().join(format!("osmptparser-{}.sqlite", std::process::id()));
    // it replaces the file
    std::fs::write(&path, "not a database").unwrap();
    set.write_sqlite(&path).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    let count = |table: &str| -> i64 {
        let sql = format!("SELECT count(*) FROM {table}");
        db.query_row(&sql, [], |row| row.get(0)).unwrap()
    };
    assert_eq!(count("routes"), 3);
    assert_eq!(count("route_masters"), 3);
    assert_eq!(count("stop_areas"), 2);
    assert_eq!(count("stations"), 4);
    assert_eq!(count("stop_area_groups"), 2);
    assert_eq!(count("route_route_masters"), 4);
    assert_eq!(count("route_stop_areas"), 3);
    assert_eq!(count("stop_area_stations"), 4);
    assert_eq!(count("stop_area_group_stop_areas"), 3);

    let sql = "SELECT r.id FROM routes r JOIN route_stop_areas l ON l.route_id = r.id
        WHERE l.stop_area_id = 3000 ORDER BY r.id";
    let mut routes = db.prepare(sql).unwrap();
    let routes: Vec<u64> = routes
        .query_map([], |r| r.get(0))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(routes, vec![1000, 1001]);

    let sql = "SELECT tags_json, geometry_wkb FROM stations WHERE osm_type = 'node'";
    let (tags, wkb): (String, Vec<u8>) = db
        .query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    let tags: serde_json::Value = serde_json::from_str(&tags).unwrap();
    assert_eq!(tags["name"], "Station node");
    let mut point = vec![1, 1, 0, 0, 0];
    point.extend(0.001f64.to_le_bytes());
    point.extend(0.0002f64.to_le_bytes());
    assert_eq!(wkb, point);
    // a multilinestring of one line of three points
    let sql = "SELECT geometry_wkb FROM routes WHERE id = 1000";
    let wkb: Vec<u8> = db.query_row(sql, [], |r| r.get(0)).unwrap();
    assert_eq!(wkb[..9], [1, 5, 0, 0, 0, 1, 0, 0, 0]);
    assert_eq!(wkb[9..18], [1, 2, 0, 0, 0, 3, 0, 0, 0]);
    assert_eq!(wkb.len(), 18 + 3 * 16);
    drop(routes);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn duplicate_members_do_not_duplicate_links_or_break_sqlite() {
    let osm = r#"<?xml version='1.0' encoding='UTF-8'?>
<osm version="0.6">
  <node id="1" lat="0.0" lon="0.0" version="1"/>
  <node id="2" lat="0.0" lon="0.001" version="1">
    <tag k="public_transport" v="platform"/>
  </node>
  <node id="3" lat="0.001" lon="0.001" version="1">
    <tag k="public_transport" v="station"/>
    <tag k="name" v="Central"/>
  </node>
  <way id="10" version="1">
    <nd ref="1"/><nd ref="2"/>
    <tag k="highway" v="residential"/>
  </way>
  <relation id="100" version="1">
    <member type="node" ref="2" role="platform"/>
    <member type="way" ref="10" role=""/>
    <tag k="type" v="route"/><tag k="route" v="bus"/><tag k="name" v="Bus 1"/>
  </relation>
  <relation id="200" version="1">
    <member type="relation" ref="100" role=""/>
    <member type="relation" ref="100" role=""/>
    <tag k="type" v="route_master"/><tag k="route_master" v="bus"/>
  </relation>
  <relation id="300" version="1">
    <member type="node" ref="2" role="platform"/>
    <member type="node" ref="3" role=""/>
    <member type="node" ref="3" role=""/>
    <tag k="type" v="public_transport"/><tag k="public_transport" v="stop_area"/>
  </relation>
  <relation id="400" version="1">
    <member type="relation" ref="300" role=""/>
    <member type="relation" ref="300" role=""/>
    <tag k="type" v="public_transport"/><tag k="public_transport" v="stop_area_group"/>
  </relation>
</osm>"#;
    let set = Parser::new_ptv2_from_str(osm, 1, &Options::default())
        .unwrap()
        .get_public_transport_set();
    assert_eq!(set.routes[0].route_master_ids, vec![200]);
    assert_eq!(set.stop_areas[0].station_ids.len(), 1);
    assert_eq!(set.stop_areas[0].stop_area_group_ids, vec![400]);

    #[cfg(feature = "sqlite")]
    {
        let path = std::env::temp_dir().join(format!(
            "osmptparser-dup-links-{}.sqlite",
            std::process::id()
        ));
        set.write_sqlite(&path).unwrap();
        std::fs::remove_file(path).unwrap();
    }
}

#[cfg(feature = "sqlite")]
#[test]
fn failed_sqlite_write_preserves_previous_file() {
    let mut set = linked("pbf");
    // duplicate route id triggers a PRIMARY KEY failure inside the transaction
    set.routes.push(set.routes[0].clone());
    let path = std::env::temp_dir().join(format!(
        "osmptparser-preserve-{}.sqlite",
        std::process::id()
    ));
    std::fs::write(&path, b"previous export").unwrap();
    assert!(set.write_sqlite(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"previous export");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_stop_area_needs_a_name_or_a_ref() {
    let found = |tags: &str, options: &Options| {
        let osm = format!(
            r#"<osm version="0.6">
  <node id="1" lat="0.0" lon="0.0" version="1"/>
  <node id="2" lat="0.0" lon="0.001" version="1">
    <tag k="public_transport" v="stop_position"/>
  </node>
  <way id="10" version="1"><nd ref="1"/><nd ref="2"/><tag k="highway" v="residential"/></way>
  <relation id="100" version="1">
    <member type="node" ref="2" role="stop"/>
    <member type="way" ref="10" role=""/>
    <tag k="type" v="route"/><tag k="route" v="bus"/><tag k="name" v="Bus 1"/>
  </relation>
  <relation id="300" version="1">
    <member type="node" ref="2" role="stop"/>
    <tag k="type" v="public_transport"/><tag k="public_transport" v="stop_area"/>{tags}
  </relation>
</osm>"#
        );
        let set = Parser::new_ptv2_from_str(&osm, 1, options)
            .unwrap()
            .get_public_transport_set();
        let report = set.stop_areas[0].checker.as_ref().unwrap();
        report
            .issues_of("recommended_tags")
            .map(|i| (i.severity.as_str(), i.message.clone(), i.drift))
            .collect::<Vec<_>>()
    };
    let name = r#"<tag k="name" v="Main Street"/>"#;
    let number = r#"<tag k="ref" v="123"/>"#;
    let both = format!("{name}{number}");
    let one = |severity, message: &str, drift| vec![(severity, message.to_string(), drift)];
    let relaxed = Some(osmptparser::Drift::Relaxed);
    let default = Options::default();
    assert_eq!(
        found("", &default),
        one("warning", "neither name nor ref is set", None)
    );
    assert_eq!(
        found(name, &default),
        one("info", "ref is not set", relaxed)
    );
    assert_eq!(
        found(number, &default),
        one("info", "name is not set", relaxed)
    );
    assert!(found(&both, &default).is_empty());
    let ifopt = r#"<tag k="ref:IFOPT" v="de:09184:2315"/>"#;
    let named_ifopt = format!("{name}{ifopt}");
    assert!(found(&named_ifopt, &default).is_empty());
    assert_eq!(
        found(ifopt, &default),
        one("info", "name is not set", relaxed)
    );

    // the proposal recommends both
    let strict = Options::from_json(r#"{"check": {"strict_2011": true}}"#).unwrap();
    assert_eq!(found("", &strict).len(), 2);
    assert_eq!(
        found(name, &strict),
        one("warning", "ref is not set", relaxed)
    );
    assert_eq!(
        found(&named_ifopt, &strict),
        one("warning", "ref is not set", relaxed)
    );
    assert_eq!(
        found(number, &strict),
        one("warning", "name is not set", relaxed)
    );
    assert!(found(&both, &strict).is_empty());
}

#[test]
fn stop_area_checks_see_platform_relation_tags() {
    let osm = r#"<?xml version='1.0' encoding='UTF-8'?>
<osm version="0.6">
  <node id="1" lat="0.0" lon="0.0" version="1"/>
  <node id="2" lat="0.0" lon="0.001" version="1">
    <tag k="public_transport" v="stop_position"/>
  </node>
  <way id="10" version="1">
    <nd ref="1"/><nd ref="2"/>
    <tag k="highway" v="residential"/>
  </way>
  <relation id="50" version="1">
    <member type="way" ref="10" role="outer"/>
    <tag k="type" v="multipolygon"/><tag k="public_transport" v="platform"/>
  </relation>
  <relation id="100" version="1">
    <member type="node" ref="2" role="stop"/>
    <member type="relation" ref="50" role="platform"/>
    <member type="way" ref="10" role=""/>
    <tag k="type" v="route"/><tag k="route" v="bus"/><tag k="name" v="Bus 1"/>
  </relation>
  <relation id="300" version="1">
    <member type="node" ref="2" role="stop"/>
    <member type="relation" ref="50" role=""/>
    <tag k="type" v="public_transport"/><tag k="public_transport" v="stop_area"/>
    <tag k="name" v="A"/><tag k="ref" v="1"/>
  </relation>
</osm>"#;
    let set = Parser::new_ptv2_from_str(osm, 1, &Options::default())
        .unwrap()
        .get_public_transport_set();
    assert_eq!(set.stop_areas.len(), 1);
    let area_issues = issues(&set.stop_areas[0].checker);
    assert!(area_issues.contains(&("member_roles", "ptv2", "warning")));
    assert!(!area_issues.iter().any(|(c, _, _)| *c == "has_platform"));
}

#[test]
fn stop_position_with_legacy_bus_stop_does_not_satisfy_has_platform() {
    let osm = r#"<?xml version='1.0' encoding='UTF-8'?>
<osm version="0.6">
  <node id="1" lat="0.0" lon="0.0" version="1"/>
  <node id="2" lat="0.0" lon="0.001" version="1">
    <tag k="public_transport" v="stop_position"/>
    <tag k="highway" v="bus_stop"/>
  </node>
  <node id="3" lat="0.001" lon="0.001" version="1">
    <tag k="public_transport" v="station"/>
    <tag k="name" v="Central"/>
  </node>
  <way id="10" version="1">
    <nd ref="1"/><nd ref="2"/>
    <tag k="highway" v="residential"/>
  </way>
  <relation id="100" version="1">
    <member type="node" ref="2" role="stop"/>
    <member type="way" ref="10" role=""/>
    <tag k="type" v="route"/><tag k="route" v="bus"/><tag k="name" v="Bus 1"/>
  </relation>
  <relation id="300" version="1">
    <member type="node" ref="2" role="stop"/>
    <member type="node" ref="3" role=""/>
    <tag k="type" v="public_transport"/><tag k="public_transport" v="stop_area"/>
    <tag k="name" v="A"/><tag k="ref" v="1"/>
  </relation>
</osm>"#;
    let set = Parser::new_ptv2_from_str(osm, 1, &Options::default())
        .unwrap()
        .get_public_transport_set();
    assert_eq!(set.stop_areas.len(), 1);
    let area_issues = issues(&set.stop_areas[0].checker);
    assert!(area_issues.contains(&("has_platform", "ptv2", "warning")));
}

#[test]
fn non_stop_route_members_do_not_link_stop_areas() {
    let osm = r#"<?xml version='1.0' encoding='UTF-8'?>
<osm version="0.6">
  <node id="1" lat="0.0" lon="0.0" version="1"/>
  <node id="2" lat="0.0" lon="0.001" version="1"/>
  <node id="3" lat="0.001" lon="0.001" version="1">
    <tag k="public_transport" v="station"/>
    <tag k="name" v="Central"/>
  </node>
  <way id="10" version="1">
    <nd ref="1"/><nd ref="2"/>
    <tag k="highway" v="residential"/>
  </way>
  <relation id="100" version="1">
    <member type="node" ref="3" role=""/>
    <member type="way" ref="10" role=""/>
    <tag k="type" v="route"/><tag k="route" v="bus"/><tag k="name" v="Bus 1"/>
  </relation>
  <relation id="300" version="1">
    <member type="node" ref="3" role=""/>
    <tag k="type" v="public_transport"/><tag k="public_transport" v="stop_area"/>
    <tag k="name" v="A"/>
  </relation>
</osm>"#;
    let set = Parser::new_ptv2_from_str(osm, 1, &Options::default())
        .unwrap()
        .get_public_transport_set();
    assert_eq!(set.routes.len(), 1);
    assert!(set.routes[0].stop_area_ids.is_empty());
    assert!(set.stop_areas.is_empty());
}

#[test]
fn nameless_routes_are_parsed_and_missing_name_is_relaxed_info() {
    let osm = r#"<?xml version='1.0' encoding='UTF-8'?>
<osm version="0.6">
  <node id="1" lat="0.0" lon="0.0" version="1"/>
  <node id="2" lat="0.0" lon="0.001" version="1"/>
  <way id="10" version="1">
    <nd ref="1"/><nd ref="2"/>
    <tag k="highway" v="residential"/>
  </way>
  <relation id="100" version="1">
    <member type="way" ref="10" role=""/>
    <tag k="type" v="route"/>
    <tag k="route" v="bus"/>
    <tag k="ref" v="1"/>
    <tag k="from" v="A"/>
    <tag k="to" v="B"/>
    <tag k="operator" v="Op"/>
    <tag k="network" v="Net"/>
  </relation>
</osm>"#;
    let set = Parser::new_ptv2_from_str(osm, 1, &Options::default())
        .unwrap()
        .get_public_transport_set();
    assert_eq!(set.routes.len(), 1);
    let report = set.routes[0].checker.as_ref().unwrap();
    let rec = report.check("recommended_tags").unwrap();
    assert_eq!(rec.status.as_str(), "info");
    let rec_issues: Vec<_> = report.issues_of("recommended_tags").collect();
    assert_eq!(rec_issues.len(), 1);
    assert_eq!(rec_issues[0].data["key"], "name");
    assert_eq!(rec_issues[0].severity.as_str(), "info");
    assert_eq!(rec_issues[0].drift, Some(osmptparser::Drift::Relaxed));
    assert_eq!(
        report.check("name_format").unwrap().status.as_str(),
        "skipped"
    );
}

/// runs the command line on `file`: whether it succeeded, what it printed and its errors
fn run(file: &std::path::Path, args: &[&str]) -> (bool, String, String) {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_osmptparser"))
        .arg(file)
        .args(args)
        .output()
        .unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (
        output.status.success(),
        text(output.stdout),
        text(output.stderr),
    )
}

#[test]
fn the_command_line_prints_the_repaired_areas() {
    // way 1 is a square with a gap of 111 m between its ends, way 2 is far from closed
    let osm = r#"{"elements": [
        {"type": "node", "id": 1, "lat": 0, "lon": 0},
        {"type": "node", "id": 2, "lat": 0, "lon": 0.01},
        {"type": "node", "id": 3, "lat": 0.01, "lon": 0.01},
        {"type": "node", "id": 4, "lat": 0.001, "lon": 0},
        {"type": "way", "id": 1, "nodes": [1, 2, 3, 4], "tags": {"natural": "beach"}},
        {"type": "way", "id": 2, "nodes": [1, 2, 3], "tags": {"natural": "beach"}}
    ]}"#;
    let file = std::env::temp_dir().join(format!("osmptparser-{}-gap.json", std::process::id()));
    std::fs::write(&file, osm).unwrap();
    let areas = |gap: &str| {
        let (success, out, _) = run(&file, &["-f", "natural=beach", "-g", gap]);
        assert!(success);
        let areas: Vec<serde_json::Value> = serde_json::from_str(&out).unwrap();
        areas
            .iter()
            .map(|a| {
                let properties = &a["properties"];
                let code = properties["parse_status"]["code"].as_u64().unwrap();
                (properties["id"].as_u64().unwrap(), code)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(areas("150"), vec![(1, 102)]);
    assert_eq!(areas("50"), vec![]);
    std::fs::remove_file(&file).unwrap();
}

#[test]
fn a_pbf_that_cannot_be_read_whole_is_an_error() {
    let pbf = std::fs::read("tests/test.pbf").unwrap();
    let file = std::env::temp_dir().join(format!("osmptparser-{}-cut.pbf", std::process::id()));
    std::fs::write(&file, &pbf[..pbf.len() - 1]).unwrap();
    for args in [["-p"].as_slice(), &["-f", "name"]] {
        let (success, out, error) = run(&file, args);
        assert!(!success);
        assert_eq!(out, "");
        assert!(
            error.contains("the file ends in the middle of a blob"),
            "{}",
            error
        );
        assert!(!error.contains("panicked"), "{}", error);
    }
    std::fs::remove_file(&file).unwrap();
}
