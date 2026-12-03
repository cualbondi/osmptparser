use osmptparser::{Area, ParseStatus, Parser};

#[test]
fn get_public_transports() {
    let parser = Parser::new_ptv2("tests/test.pbf", 1).unwrap();
    let ptsvec = parser.get_public_transports(1500_f64);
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
    let parser = Parser::new_ptv2("tests/test.pbf", 1).unwrap();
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

    let parser = Parser::new_ptv2("tests/areas.pbf", 1).unwrap();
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
        Parser::new_ptv2("tests/test.pbf", cpus)
            .unwrap()
            .get_public_transports(1500_f64)
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(pt_ids(1), vec![85965, 2030162]);
    assert_eq!(pt_ids(1), pt_ids(4));
}

#[test]
fn get_public_transports_skips_platform_way_members() {
    let parser = Parser::new_ptv2("tests/areas.pbf", 1).unwrap();
    let pts = parser.get_public_transports(500.0);
    assert_eq!(pts.iter().map(|p| p.id).collect::<Vec<_>>(), vec![400, 500]);

    // route 400: ways 1 + 2 form a closed ring around the province, way 8 is a
    // platform area beside the road and must not be chained in
    let bus = &pts[0];
    assert_eq!(bus.tags["name"], "Bus");
    assert_eq!(bus.parse_status, ParseStatus::Ok);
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
    assert_eq!(out_of_order.parse_status, ParseStatus::Sorted);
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
    let parser = Parser::new_ptv2("tests/r1904069.pbf", 1).unwrap();
    let pts = parser.get_public_transports(500.0);
    assert_eq!(pts.len(), 1);
    assert_eq!(pts[0].id, 1904069);
    assert_eq!(pts[0].parse_status, ParseStatus::JoinedSorted);
    assert_eq!(pts[0].geometry.len(), 1);
}

#[test]
fn get_public_transports_splices_a_loop_listed_apart_from_the_route() {
    // r16408906 (bus, Neuquén) version 19: the turnaround loop at the end of the
    // out-and-back stem near the start is listed after the last way, and 3 ways
    // before the end are missing (a gap within tolerance)
    let parser = Parser::new_ptv2("tests/r16408906.pbf", 1).unwrap();
    let pts = parser.get_public_transports(500.0);
    assert_eq!(pts.len(), 1);
    assert_eq!(pts[0].id, 16408906);
    assert_eq!(pts[0].parse_status, ParseStatus::JoinedSorted);
    assert_eq!(pts[0].geometry.len(), 1);
}

#[test]
fn get_public_transports_sorts_from_any_piece_when_the_greedy_walk_strands_some() {
    // r5317321 (bus, Línea 9A) version 11: nearest-neighbour sorts from the first
    // way and from the first free endpoint both leave pieces beyond the gap tolerance
    let parser = Parser::new_ptv2("tests/r5317321.pbf", 1).unwrap();
    let pts = parser.get_public_transports(500.0);
    assert_eq!(pts.len(), 1);
    assert_eq!(pts[0].id, 5317321);
    assert_eq!(pts[0].parse_status, ParseStatus::JoinedSorted);
    assert_eq!(pts[0].geometry.len(), 1);
}

#[test]
fn get_public_transports_drives_a_stem_listed_once_out_and_back() {
    // r15671171 (bus, Línea 4) version 13: the stem to the loop at the far end is
    // listed once, so the route forks where the loop starts
    let parser = Parser::new_ptv2("tests/r15671171.pbf", 1).unwrap();
    let pts = parser.get_public_transports(500.0);
    assert_eq!(pts.len(), 1);
    assert_eq!(pts[0].id, 15671171);
    assert_eq!(pts[0].parse_status, ParseStatus::Sorted);
    assert_eq!(pts[0].geometry.len(), 1);
}

#[test]
fn get_public_transports_keeps_the_shorter_jumps_when_splicing_a_loop_still_joins_gaps() {
    // r5401980 (bus, line 40, Donostia) version 55: its roundabouts splice in,
    // but the spliced line jumps two 360 m gaps the listed order does not
    let parser = Parser::new_ptv2("tests/r5401980.pbf", 1).unwrap();
    let pts = parser.get_public_transports(500.0);
    assert_eq!(pts.len(), 1);
    assert_eq!(pts[0].id, 5401980);
    assert_eq!(pts[0].parse_status, ParseStatus::Joined);
    assert_eq!(pts[0].geometry.len(), 1);
}
