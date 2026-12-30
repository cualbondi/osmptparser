//! The report of the converter: which workarounds were needed to build the line

use rustc_hash::FxHashSet;
use serde_json::{json, Map, Value};

use super::options::Workarounds;
use super::parse_status::ParseStatus;
use super::relation::{count_components, dist_haversine, edges, way_length, Line, Node, Way};
use super::report::{bbox, Check, Element, Issue, OsmType, Report, Severity};

/// ids of the converter checks, in the order they are reported, with the v4 parse
/// status code each one replaces
pub const CHECKS: [(&str, Option<u64>); 9] = [
    ("sorted", Some(101)),
    ("gaps_joined", Some(102)),
    ("way_removed", Some(104)),
    ("group_removed", Some(105)),
    ("duplicates_removed", Some(106)),
    ("loops_spliced", None),
    ("spurs_driven_back", None),
    ("roundabouts_cut", None),
    ("broken", Some(501)),
];

/// meters with one decimal, for the `data` of an issue
pub(super) fn meters(distance: f64) -> Value {
    json!((distance * 10.0).round() / 10.0)
}

pub(super) fn way_element(way: &Way) -> Element {
    Element {
        osm_type: OsmType::Way,
        id: way.id,
        role: Some(way.role.clone()),
    }
}

fn issue(
    check: &'static str,
    severity: Severity,
    message: String,
    data: Value,
    ways: &[&Way],
    nodes: &[&Node],
) -> Issue {
    let way_nodes = ways.iter().flat_map(|w| w.nodes.iter());
    let points = way_nodes
        .chain(nodes.iter().copied())
        .map(|n| (n.lon, n.lat));
    let node_element = |n: &&Node| Element {
        osm_type: OsmType::Node,
        id: n.id,
        role: None,
    };
    Issue {
        check,
        group: None,
        category: None,
        drift: None,
        severity,
        message,
        elements: ways
            .iter()
            .map(|w| way_element(w))
            .chain(nodes.iter().map(node_element))
            .collect(),
        bbox: bbox(points),
        data: data.as_object().cloned().unwrap_or_else(Map::new),
    }
}

/// the ways that have a step of `nodes` on them, each one once
fn ways_along<'a>(ways: &[&'a Way], nodes: &[Node]) -> Vec<&'a Way> {
    let steps: FxHashSet<(u64, u64)> = edges(nodes).collect();
    let mut seen = FxHashSet::default();
    ways.iter()
        .filter(|w| edges(&w.nodes).any(|e| steps.contains(&e)) && seen.insert(w.id))
        .copied()
        .collect()
}

/// the ways listed more than once (the same nodes, in either direction), each one once
fn repeated<'a>(ways: &[&'a Way]) -> Vec<&'a Way> {
    let same = |a: &Way, b: &Way| a.nodes == b.nodes || a.nodes.iter().eq(b.nodes.iter().rev());
    let mut seen = FxHashSet::default();
    (0..ways.len())
        .filter(|&i| ways[..i].iter().any(|w| same(w, ways[i])) && seen.insert(ways[i].id))
        .map(|i| ways[i])
        .collect()
}

fn ids(ways: &[&Way]) -> String {
    let ids: Vec<String> = ways.iter().map(|w| w.id.to_string()).collect();
    ids.join(", ")
}

fn gaps_joined(line: &Line) -> Vec<Issue> {
    line.gaps
        .iter()
        .map(|(from, to)| {
            let distance = dist_haversine(from, to);
            issue(
                "gaps_joined",
                Severity::Warning,
                format!(
                    "a gap of {:.0} m between node {} and node {} was joined",
                    distance, from.id, to.id
                ),
                json!({ "distance_m": meters(distance) }),
                &[],
                &[from, to],
            )
        })
        .collect()
}

fn removed(check: &'static str, ways: &[&Way], line: &Line) -> Vec<Issue> {
    let removed: Vec<&Way> = line.removed.iter().map(|&i| ways[i]).collect();
    let length: f64 = removed.iter().map(|w| way_length(&w.nodes)).sum();
    vec![issue(
        check,
        Severity::Warning,
        format!("left out to build the linestring: way {}", ids(&removed)),
        json!({ "length_m": meters(length) }),
        &removed,
        &[],
    )]
}

/// The converter report of a `line` built from the itinerary `ways` of a route
pub(super) fn report(ways: &[&Way], line: &Line, workarounds: &Workarounds) -> Report {
    let warning = |check, message: String, data, ways: &[&Way]| {
        issue(check, Severity::Warning, message, data, ways, &[])
    };
    let mut report = Report::default();
    for (id, code) in CHECKS {
        let enabled = match id {
            "sorted" => workarounds.sort,
            "gaps_joined" => workarounds.join_gaps.is_some(),
            "way_removed" | "group_removed" => workarounds.remove_ways.is_some(),
            "duplicates_removed" => workarounds.remove_duplicates,
            "loops_spliced" => workarounds.splice_loops,
            "spurs_driven_back" => workarounds.drive_back_spurs.is_some(),
            "roundabouts_cut" => workarounds.cut_roundabouts,
            _ => true,
        };
        let check = Check::new(id, None, None, code);
        if !enabled {
            report.skip(check, "disabled");
            continue;
        }
        let issues = match id {
            "sorted" if line.sorted => vec![warning(
                id,
                "ways were reordered to build the linestring".to_string(),
                json!({}),
                &[],
            )],
            "gaps_joined" => gaps_joined(line),
            "way_removed" if line.status == ParseStatus::WayRemoved => removed(id, ways, line),
            "group_removed" if line.status == ParseStatus::GroupRemoved => removed(id, ways, line),
            "duplicates_removed" if line.status == ParseStatus::DuplicatesRemoved => {
                let repeated = repeated(ways);
                let message = format!(
                    "ways listed more than once were used once: way {}",
                    ids(&repeated)
                );
                vec![warning(id, message, json!({}), &repeated)]
            }
            "loops_spliced" => line
                .loops
                .iter()
                .map(|nodes| {
                    let along = ways_along(ways, nodes);
                    let message = format!(
                        "a loop listed apart from the route was spliced into it: way {}",
                        ids(&along)
                    );
                    warning(id, message, json!({}), &along)
                })
                .collect(),
            "spurs_driven_back" => line
                .spurs
                .iter()
                .map(|(nodes, length)| {
                    let along = ways_along(ways, nodes);
                    let message = format!(
                        "a dead end listed once was driven out and back: way {}",
                        ids(&along)
                    );
                    warning(id, message, json!({ "length_m": meters(*length) }), &along)
                })
                .collect(),
            "roundabouts_cut" => line
                .roundabouts
                .iter()
                .map(|(way, entry, exit)| {
                    let message = format!(
                        "a roundabout listed whole was driven from node {} to node {} only: way {}",
                        entry.id, exit.id, ways[*way].id
                    );
                    let data = json!({ "entry_node": entry.id, "exit_node": exit.id });
                    let nodes = [entry, exit];
                    issue(id, Severity::Warning, message, data, &[ways[*way]], &nodes)
                })
                .collect(),
            "broken" if line.status == ParseStatus::Broken => {
                let nodes: Vec<Vec<Node>> = ways.iter().map(|w| w.nodes.clone()).collect();
                let components = count_components(&nodes, 0.0);
                let found = match components {
                    1 => "the ways are connected but do not form one line".to_string(),
                    _ => format!("the ways form {} disconnected groups", components),
                };
                vec![issue(
                    id,
                    Severity::Error,
                    format!("no linestring could be built: {}", found),
                    json!({ "components": components }),
                    &[],
                    &[],
                )]
            }
            _ => Vec::new(),
        };
        report.add(check, issues);
    }
    report
}
