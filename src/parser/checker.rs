//! The PTv2 checker: is a route relation mapped as the Public Transport proposal asks.
//! It reads the relation as mapped, in member order, and never looks at the converter.

use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{json, Map, Value};

use super::converter::meters;
use super::options::{CheckOptions, DrivingSide};
use super::relation::{
    dist_haversine, is_itinerary_role, Member, Node, Relation, Way, RAIL_ROUTES,
};
use super::report::{bbox, Check, Drift, Element, Issue, OsmType, Report, Severity};

/// ids of the checks, their group and their category, in the order they are reported.
/// `ptv2`: the rule is in the PTv2 proposal. `custom`: it is not
pub const CHECKS: [(&str, &str, &str); 38] = [
    ("required_tags", "tags", "ptv2"),
    ("recommended_tags", "tags", "ptv2"),
    ("route_master", "tags", "ptv2"),
    ("version_tag", "tags", "custom"),
    ("roundtrip", "tags", "custom"),
    ("from_to_names", "tags", "custom"),
    ("route_master_tags", "tags", "custom"),
    ("route_multiple_masters", "tags", "custom"),
    ("name_format", "tags", "ptv2"),
    ("schedule_tags", "tags", "custom"),
    ("member_roles", "members", "ptv2"),
    ("member_order", "members", "ptv2"),
    ("member_types", "members", "ptv2"),
    ("has_ways", "members", "ptv2"),
    ("has_stops", "members", "ptv2"),
    ("stop_platform_pairs", "members", "ptv2"),
    ("stop_platform_pairs_near", "members", "custom"),
    ("stop_tags", "stops", "ptv2"),
    ("stop_mode", "stops", "ptv2"),
    ("stops_on_ways", "stops", "ptv2"),
    ("platforms_off_ways", "stops", "custom"),
    ("ways_not_platforms", "stops", "ptv2"),
    ("stops_order", "stops", "ptv2"),
    ("route_ends_at_stops", "stops", "ptv2"),
    ("stops_near_route", "stops", "custom"),
    ("entry_exit_roles", "stops", "custom"),
    ("platform_mode", "stops", "custom"),
    ("ways_end_at_stops", "stops", "custom"),
    ("ways_end_near_platforms", "stops", "custom"),
    ("platforms_order", "stops", "ptv2"),
    ("platforms_side", "stops", "custom"),
    ("ways_connected", "ways", "custom"),
    ("ways_sorted", "ways", "ptv2"),
    ("oneway_direction", "ways", "custom"),
    ("way_types", "ways", "custom"),
    ("way_access", "ways", "custom"),
    ("way_suitable", "ways", "custom"),
    ("way_barriers", "ways", "custom"),
];

/// checks whose whole PTv2 rule practice drifted from (see `ptv2-drift.md`)
fn drift_of(check: &str) -> Option<Drift> {
    (check == "name_format").then_some(Drift::Contradicted)
}

const ROLES: [&str; 8] = [
    "",
    "hail_and_ride",
    "stop",
    "stop_entry_only",
    "stop_exit_only",
    "platform",
    "platform_entry_only",
    "platform_exit_only",
];

/// tags the spec maps to `public_transport=stop_position`
const LEGACY_STOP_TAGS: [(&str, &str); 3] = [
    ("highway", "bus_stop"),
    ("railway", "tram_stop"),
    ("railway", "halt"),
];

/// tags the spec maps to `public_transport=platform`
const LEGACY_PLATFORM_TAGS: [(&str, &str); 3] = [
    ("highway", "bus_stop"),
    ("highway", "platform"),
    ("railway", "platform"),
];

const PLATFORM_WAY_TAGS: [(&str, &str); 3] = [
    ("public_transport", "platform"),
    ("highway", "platform"),
    ("railway", "platform"),
];

/// `route=*` of the routes that run on roads
const ROAD_ROUTES: [&str; 5] = ["bus", "trolleybus", "coach", "share_taxi", "school_bus"];

/// how far from the route a platform can be to be a platform of that part of the route
const PLATFORM_NEAR_M: f64 = 50.0;

/// two parts of the route whose distances to a platform differ in less than this are as near
/// to it: well under the 1 cm of the osm coordinates and over the rounding of the distances
const SAME_DISTANCE_M: f64 = 0.001;

const ARROWS: [&str; 4] = ["=>", "->", "→", "⇒"];

/// `service=*` of the service roads a bus route is not expected on
const MINOR_SERVICE: [&str; 5] = [
    "driveway",
    "parking_aisle",
    "drive-through",
    "alley",
    "emergency_access",
];

/// `highway=*` of the ways that are not for vehicles
const NO_VEHICLE_HIGHWAYS: [&str; 5] = ["footway", "cycleway", "path", "pedestrian", "steps"];

/// `barrier=*` a vehicle can pass
const OPEN_BARRIERS: [&str; 10] = [
    "no",
    "kerb",
    "entrance",
    "toll_booth",
    "bus_trap",
    "height_restrictor",
    "cattle_grid",
    "border_control",
    "sally_port",
    "coupure",
];

const ACCESS_OPEN: [&str; 5] = ["yes", "destination", "designated", "permissive", "official"];

const HAS_WAYS_FAILED: &str = "has_ways failed";
const HAS_STOPS_FAILED: &str = "has_stops failed";

/// the issues of a check, or why it was skipped
type Outcome = Result<Vec<Issue>, String>;

fn is_stop(member: &Member) -> bool {
    member.role.starts_with("stop")
}

fn is_platform(member: &Member) -> bool {
    member.role.starts_with("platform")
}

fn is_closed(way: &Way) -> bool {
    way.nodes.len() > 1 && way.nodes[0] == way.nodes[way.nodes.len() - 1]
}

/// OSM duration per Key:interval / Key:duration: positive minutes (`10`), `H:MM` / `HH:MM`,
/// `H:MM:SS` / `HH:MM:SS`, or ISO-8601 `PT...` (`PT10M`, `PT1H30M`).
fn is_valid_osm_duration(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty() {
        return false;
    }
    if s.bytes().all(|b| b.is_ascii_digit()) {
        return s.parse::<u64>().is_ok_and(|n| n > 0);
    }
    if s.contains(':') {
        let parts: Vec<&str> = s.split(':').collect();
        if !(parts.len() == 2 || parts.len() == 3) {
            return false;
        }
        if parts[0].is_empty()
            || !parts[0].bytes().all(|b| b.is_ascii_digit())
            || parts[1..]
                .iter()
                .any(|p| p.len() != 2 || !p.bytes().all(|b| b.is_ascii_digit()))
        {
            return false;
        }
        let Ok(h) = parts[0].parse::<u64>() else {
            return false;
        };
        let Ok(m) = parts[1].parse::<u64>() else {
            return false;
        };
        let sec = if parts.len() == 3 {
            match parts[2].parse::<u64>() {
                Ok(v) if v < 60 => v,
                _ => return false,
            }
        } else {
            0
        };
        return m < 60 && (h > 0 || m > 0 || sec > 0);
    }
    if let Some(rest) = s.strip_prefix("PT").or_else(|| s.strip_prefix("pt")) {
        if rest.is_empty() {
            return false;
        }
        let mut total = 0u64;
        let mut digits = String::new();
        let mut last_unit = 0u8;
        for ch in rest.chars() {
            if ch.is_ascii_digit() {
                digits.push(ch);
            } else {
                let unit = match ch.to_ascii_uppercase() {
                    'H' => 1,
                    'M' => 2,
                    'S' => 3,
                    _ => return false,
                };
                if digits.is_empty() || unit <= last_unit {
                    return false;
                }
                let Ok(v) = digits.parse::<u64>() else {
                    return false;
                };
                total = total.saturating_add(v);
                digits.clear();
                last_unit = unit;
            }
        }
        return digits.is_empty() && total > 0;
    }
    false
}

/// Semicolon-separated `<duration> @ <condition>` entries per Key:interval.
fn is_valid_interval_conditional(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty() {
        return false;
    }
    s.split(';').all(|entry| {
        let Some((val, cond)) = entry.split_once('@') else {
            return false;
        };
        is_valid_osm_duration(val) && !cond.trim().is_empty()
    })
}

/// whether another way can connect to `way` at the node `id`: at its end nodes,
/// or at any node when it is closed (a roundabout)
fn links_at(way: &Way, id: u64) -> bool {
    if is_closed(way) {
        way.nodes.iter().any(|n| n.id == id)
    } else {
        way.nodes[0].id == id || way.nodes[way.nodes.len() - 1].id == id
    }
}

/// two consecutive ways connect when they share a node that is an end node of both
fn connect(a: &Way, b: &Way) -> bool {
    a.nodes
        .iter()
        .any(|n| links_at(a, n.id) && links_at(b, n.id))
}

fn tag<'a>(tags: &'a super::relation::Tags, key: &str) -> Option<&'a str> {
    tags.get(key).map(String::as_str)
}

/// meters to the east and to the north of the node `p` where another node is
fn local_to(p: &Node) -> impl Fn(&Node) -> (f64, f64) {
    let radius = 6_371_000_f64;
    let scale = p.lat.to_radians().cos();
    let (lat, lon) = (p.lat, p.lon);
    move |n| {
        (
            radius * (n.lon - lon).to_radians() * scale,
            radius * (n.lat - lat).to_radians(),
        )
    }
}

/// whether the segment between `a` and `b` is clearly further than `meters` from the origin,
/// all of it to one side: true for most segments, and much faster than their distance
fn is_far((ax, ay): (f64, f64), (bx, by): (f64, f64), meters: f64) -> bool {
    // more than what rounding can change in the distance
    let far = meters + 0.001;
    let beyond = |a: f64, b: f64| (a > far && b > far) || (a < -far && b < -far);
    beyond(ax, bx) || beyond(ay, by)
}

/// meters from the origin to the segment between `a` and `b`
fn segment_distance((ax, ay): (f64, f64), (bx, by): (f64, f64)) -> f64 {
    let (dx, dy) = (bx - ax, by - ay);
    let length_sq = dx * dx + dy * dy;
    let t = if length_sq > 0.0 {
        (-(ax * dx + ay * dy) / length_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (ax + t * dx).hypot(ay + t * dy)
}

/// the nearest point of the segment between `a` and `b` to the origin:
/// meters to it, how far along the segment it is (0 to 1), and which side of the
/// segment the origin is on (positive on its left, negative on its right)
fn locate((ax, ay): (f64, f64), (bx, by): (f64, f64)) -> (f64, f64, f64) {
    let (dx, dy) = (bx - ax, by - ay);
    let length_sq = dx * dx + dy * dy;
    let along = if length_sq > 0.0 {
        (-(ax * dx + ay * dy) / length_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let distance = (ax + along * dx).hypot(ay + along * dy);
    (distance, along, dy * ax - dx * ay)
}

/// a name without what it has in parentheses
fn plain(name: &str) -> String {
    let mut plain = String::new();
    let mut depth = 0;
    for c in name.chars() {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            _ if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// whether `part` is in `whole` as whole words
fn part_of(part: &str, whole: &str) -> bool {
    let edge = |c: Option<char>| c.is_none_or(|c| " /,-.".contains(c));
    !part.is_empty()
        && whole.match_indices(part).any(|(at, _)| {
            edge(whole[..at].chars().next_back()) && edge(whole[at + part.len()..].chars().next())
        })
}

/// whether two names of a place are the same, or one is a part of the other
/// ("Terminal" and "Terminal (Platform 3)", "Centro" and "Rosario - Centro")
fn names_match(a: &str, b: &str) -> bool {
    let (a, b) = (plain(a), plain(b));
    a == b || part_of(&a, &b) || part_of(&b, &a)
}

/// A route relation and what the checks look up in it
struct Route<'a> {
    relation: &'a Relation,
    options: &'a CheckOptions,
    /// `route=*` of the relation
    mode: &'a str,
    /// itinerary ways with nodes, in member order
    ways: Vec<&'a Way>,
    /// ids of the nodes of the itinerary ways
    way_nodes: FxHashSet<u64>,
    /// members with a stop role, in member order
    stops: Vec<&'a Member>,
    /// members with a platform role, in member order
    platforms: Vec<&'a Member>,
    /// the node members the file has
    node_by_id: FxHashMap<u64, &'a Node>,
    /// the way members the file has
    way_by_id: FxHashMap<u64, &'a Way>,
}

impl<'a> Route<'a> {
    fn new(relation: &'a Relation, options: &'a CheckOptions) -> Self {
        let ways = relation.itinerary_ways();
        let members = &relation.members;
        Route {
            relation,
            options,
            mode: tag(&relation.tags, "route").unwrap_or(""),
            way_nodes: ways
                .iter()
                .flat_map(|w| w.nodes.iter().map(|n| n.id))
                .collect(),
            ways,
            stops: members.iter().filter(|m| is_stop(m)).collect(),
            platforms: members.iter().filter(|m| is_platform(m)).collect(),
            node_by_id: relation.stops.iter().map(|n| (n.id, n)).collect(),
            way_by_id: relation.ways.iter().map(|w| (w.id, w)).collect(),
        }
    }

    fn node(&self, member: &Member) -> Option<&'a Node> {
        match member.osm_type {
            OsmType::Node => self.node_by_id.get(&member.id).copied(),
            _ => None,
        }
    }

    fn way(&self, member: &Member) -> Option<&'a Way> {
        match member.osm_type {
            OsmType::Way => self.way_by_id.get(&member.id).copied(),
            _ => None,
        }
    }

    /// the nodes of a member: itself, or the nodes of the way. None for a relation
    /// or when the file does not have it
    fn nodes(&self, member: &Member) -> Vec<&'a Node> {
        let way_nodes = self.way(member).into_iter().flat_map(|w| w.nodes.iter());
        self.node(member).into_iter().chain(way_nodes).collect()
    }

    fn tags(&self, member: &Member) -> Option<&'a super::relation::Tags> {
        let way_tags = self.way(member).map(|w| &w.tags);
        self.node(member).map(|n| &n.tags).or(way_tags)
    }

    /// the stops of the route: its stop positions, or its platforms when there are more
    fn route_stops(&self) -> &Vec<&'a Member> {
        if self.stops.len() >= self.platforms.len() {
            &self.stops
        } else {
            &self.platforms
        }
    }

    /// members with a stop or platform role, in member order
    fn stops_and_platforms(&self) -> Vec<&'a Member> {
        let members = self.relation.members.iter();
        members.filter(|m| is_stop(m) || is_platform(m)).collect()
    }

    fn has_itinerary_ways(&self) -> bool {
        let mut members = self.relation.members.iter();
        members.any(|m| m.osm_type == OsmType::Way && is_itinerary_role(&m.role))
    }

    fn issue(
        &self,
        check: &'static str,
        severity: Severity,
        message: String,
        members: &[&Member],
        data: Value,
    ) -> Issue {
        let nodes = members.iter().flat_map(|m| self.nodes(m));
        Issue {
            check,
            group: CHECKS.iter().find(|c| c.0 == check).map(|c| c.1),
            category: CHECKS.iter().find(|c| c.0 == check).map(|c| c.2),
            drift: drift_of(check),
            severity,
            message,
            elements: members
                .iter()
                .map(|m| Element {
                    osm_type: m.osm_type,
                    id: m.id,
                    role: Some(m.role.clone()),
                })
                .collect(),
            bbox: bbox(nodes.map(|n| (n.lon, n.lat))),
            data: data.as_object().cloned().unwrap_or_else(Map::new),
        }
    }

    /// severity of a recommended rule that practice does not follow
    fn relaxed(&self) -> Severity {
        if self.options.strict_2011 {
            Severity::Warning
        } else {
            Severity::Info
        }
    }

    fn run(&self, check: &'static str) -> Outcome {
        match check {
            "required_tags" => Ok(self.required_tags()),
            "recommended_tags" => Ok(self.recommended_tags()),
            "route_master" => Ok(self.route_master()),
            "version_tag" => Ok(self.version_tag()),
            "roundtrip" => self.roundtrip(),
            "from_to_names" => self.names_of_ends(),
            "member_roles" => Ok(self.member_roles()),
            "member_order" => Ok(self.member_order()),
            "member_types" => Ok(self.member_types()),
            "has_ways" => Ok(self.has_ways()),
            "has_stops" => Ok(self.has_stops()),
            "stop_platform_pairs" => Ok(self.stop_platform_pairs()),
            "stop_platform_pairs_near" => Ok(self.stop_platform_pairs_near()),
            "stop_tags" => Ok(self.stop_tags()),
            "stop_mode" => Ok(self.stop_mode()),
            "stops_on_ways" => self.stops_on_ways(),
            "platforms_off_ways" => self.platforms_off_ways(),
            "ways_not_platforms" => Ok(self.ways_not_platforms()),
            "stops_order" => self.stops_order(),
            "route_ends_at_stops" => self.route_ends_at_stops(),
            "stops_near_route" => self.stops_near_route(),
            "entry_exit_roles" => Ok(self.entry_exit_roles()),
            "ways_connected" => self.ways_connected(),
            "ways_sorted" => self.ways_sorted(),
            "oneway_direction" => self.oneway_direction(),
            "way_types" => Ok(self.way_types()),
            "way_access" => Ok(self.way_access()),
            "route_master_tags" => self.route_master_tags(),
            "route_multiple_masters" => Ok(self.route_multiple_masters()),
            "name_format" => self.name_format(),
            "schedule_tags" => Ok(self.schedule_tags()),
            "platform_mode" => Ok(self.platform_mode()),
            "ways_end_at_stops" => self.ways_end_at_stops(),
            "ways_end_near_platforms" => self.ways_end_near_platforms(),
            "platforms_order" => self.platforms_order(),
            "platforms_side" => self.platforms_side(),
            "way_suitable" => Ok(self.way_suitable()),
            "way_barriers" => Ok(self.way_barriers()),
            _ => unreachable!("unknown check {}", check),
        }
    }

    // tags

    fn required_tags(&self) -> Vec<Issue> {
        let tags = &self.relation.tags;
        let mut missing = Vec::new();
        if tag(tags, "type") != Some("route") {
            missing.push(("type", "type=route is not set"));
        }
        if self.mode.is_empty() {
            missing.push(("route", "route=* is not set"));
        }
        let issue = |(key, message): (&str, &str)| {
            let data = json!({ "key": key });
            self.issue(
                "required_tags",
                Severity::Error,
                message.to_string(),
                &[],
                data,
            )
        };
        missing.into_iter().map(issue).collect()
    }

    fn recommended_tags(&self) -> Vec<Issue> {
        let always = ["name", "from", "to"];
        let without_master = ["ref", "operator", "network"];
        let keys = always.iter().chain(
            without_master
                .iter()
                .filter(|_| !self.relation.in_route_master),
        );
        keys.filter(|key| !self.relation.tags.contains_key(**key))
            .map(|key| {
                let is_name = *key == "name";
                let mut issue = self.issue(
                    "recommended_tags",
                    if is_name {
                        self.relaxed()
                    } else {
                        Severity::Warning
                    },
                    format!("{key} is not set"),
                    &[],
                    json!({ "key": key }),
                );
                if is_name {
                    issue.drift = Some(Drift::Relaxed);
                }
                issue
            })
            .collect()
    }

    fn route_master(&self) -> Vec<Issue> {
        if self.relation.in_route_master {
            return Vec::new();
        }
        vec![self.issue(
            "route_master",
            Severity::Warning,
            "the route is not a member of a route_master relation".to_string(),
            &[],
            json!({}),
        )]
    }

    fn version_tag(&self) -> Vec<Issue> {
        let message = match tag(&self.relation.tags, "public_transport:version") {
            Some("2") => return Vec::new(),
            Some(value) => format!("public_transport:version is {value}, not 2"),
            None => "public_transport:version is not set".to_string(),
        };
        let value = tag(&self.relation.tags, "public_transport:version");
        vec![self.issue(
            "version_tag",
            Severity::Warning,
            message,
            &[],
            json!({ "value": value }),
        )]
    }

    fn roundtrip(&self) -> Outcome {
        let stops = self.route_stops();
        if stops.len() < 2 {
            return Err(HAS_STOPS_FAILED.to_string());
        }
        let (first, last) = (stops[0], stops[stops.len() - 1]);
        let same_stop = first.osm_type == last.osm_type && first.id == last.id;
        let value = tag(&self.relation.tags, "roundtrip");
        let message = match (same_stop, value == Some("yes")) {
            (true, false) => "the first and last stop are the same but roundtrip is not yes",
            (false, true) => "roundtrip is yes but the first and last stop are not the same",
            _ => return Ok(Vec::new()),
        };
        Ok(vec![self.issue(
            "roundtrip",
            Severity::Info,
            message.to_string(),
            &[first, last],
            json!({ "value": value }),
        )])
    }

    fn names_of_ends(&self) -> Outcome {
        let tags = &self.relation.tags;
        if tag(tags, "from").is_none() && tag(tags, "to").is_none() {
            return Err("recommended_tags failed".to_string());
        }
        // the first (or last) stop position and platform are the same stop
        let ends = |first: bool| -> Vec<&Member> {
            let end = |members: &Vec<&'a Member>| match first {
                true => members.first().copied(),
                false => members.last().copied(),
            };
            let named = |m: &&Member| self.tags(m).is_some_and(|t| t.contains_key("name"));
            let ends = end(&self.stops).into_iter().chain(end(&self.platforms));
            ends.filter(named).collect()
        };
        let mut compared = false;
        let mut issues = Vec::new();
        for (key, stops) in [("from", ends(true)), ("to", ends(false))] {
            let Some(value) = tag(tags, key).filter(|_| !stops.is_empty()) else {
                continue;
            };
            compared = true;
            let names: Vec<&str> = stops
                .iter()
                .filter_map(|m| tag(self.tags(m)?, "name"))
                .collect();
            if !names.contains(&value) {
                let end = if key == "from" { "first" } else { "last" };
                issues.push(self.issue(
                    "from_to_names",
                    Severity::Info,
                    format!(
                        "{key} is \"{value}\" but the {end} stop is named \"{}\"",
                        names[0]
                    ),
                    &stops,
                    json!({ "key": key, "value": value, "stop_name": names[0] }),
                ));
            }
        }
        if compared {
            Ok(issues)
        } else {
            Err("the stops have no name".to_string())
        }
    }

    fn schedule_tags(&self) -> Vec<Issue> {
        let tags = &self.relation.tags;
        let has_schedule = ["opening_hours", "interval", "interval:conditional"]
            .iter()
            .any(|k| tag(tags, k).is_some());
        let mut issues = Vec::new();
        if !has_schedule {
            issues.push(self.issue(
                "schedule_tags",
                Severity::Info,
                "no schedule tags (opening_hours, interval or interval:conditional)".to_string(),
                &[],
                json!({ "reason": "missing" }),
            ));
        }
        for key in ["interval", "duration"] {
            if let Some(value) = tag(tags, key) {
                if !is_valid_osm_duration(value) {
                    issues.push(self.issue(
                        "schedule_tags",
                        Severity::Warning,
                        format!("{key} \"{value}\" is not a valid OSM duration"),
                        &[],
                        json!({ "reason": "invalid_value", "key": key, "value": value }),
                    ));
                }
            }
        }
        if let Some(value) = tag(tags, "interval:conditional") {
            if !is_valid_interval_conditional(value) {
                issues.push(self.issue(
                    "schedule_tags",
                    Severity::Warning,
                    format!("interval:conditional \"{value}\" is not a valid conditional interval"),
                    &[],
                    json!({ "reason": "invalid_value", "key": "interval:conditional", "value": value }),
                ));
            }
        }
        issues
    }

    // members

    fn member_roles(&self) -> Vec<Issue> {
        let members = self.relation.members.iter();
        members
            .filter(|m| !ROLES.contains(&m.role.as_str()))
            .map(|m| {
                self.issue(
                    "member_roles",
                    Severity::Warning,
                    format!("role \"{}\" is not a PTv2 role", m.role),
                    &[m],
                    json!({ "role": m.role }),
                )
            })
            .collect()
    }

    fn member_order(&self) -> Vec<Issue> {
        let members = &self.relation.members;
        let is_way = |m: &Member| m.osm_type == OsmType::Way && is_itinerary_role(&m.role);
        let Some(first_way) = members.iter().position(is_way) else {
            return Vec::new();
        };
        let late: Vec<&Member> = members[first_way..]
            .iter()
            .filter(|m| is_stop(m) || is_platform(m))
            .collect();
        if late.is_empty() {
            return Vec::new();
        }
        vec![self.issue(
            "member_order",
            Severity::Warning,
            format!(
                "{} stops or platforms are listed after the first way",
                late.len()
            ),
            &late,
            json!({}),
        )]
    }

    fn member_types(&self) -> Vec<Issue> {
        let wrong = |m: &Member| -> Option<&str> {
            match m.osm_type {
                OsmType::Node if is_itinerary_role(&m.role) => {
                    Some("a member that is not a stop or platform has to be a way")
                }
                OsmType::Way | OsmType::Relation if is_stop(m) => {
                    Some("a stop position has to be a node")
                }
                OsmType::Relation if !is_platform(m) => Some("a relation can only be a platform"),
                _ => None,
            }
        };
        let members = self.relation.members.iter();
        members
            .filter_map(|m| {
                let message = wrong(m)?.to_string();
                let data = json!({ "role": m.role, "type": m.osm_type.as_str() });
                Some(self.issue("member_types", Severity::Error, message, &[m], data))
            })
            .collect()
    }

    fn has_ways(&self) -> Vec<Issue> {
        if self.has_itinerary_ways() {
            return Vec::new();
        }
        vec![self.issue(
            "has_ways",
            Severity::Error,
            "the route has no ways".to_string(),
            &[],
            json!({}),
        )]
    }

    fn has_stops(&self) -> Vec<Issue> {
        let rules = [
            (
                self.route_stops().len() < 2,
                Severity::Warning,
                "stops",
                "the route has fewer than 2 stops",
            ),
            (
                self.stops.is_empty(),
                self.relaxed(),
                "stop_positions",
                "the route has no stop positions",
            ),
            (
                self.platforms.is_empty(),
                Severity::Warning,
                "platforms",
                "the route has no platforms",
            ),
        ];
        rules
            .iter()
            .filter(|(broken, _, _, _)| *broken)
            .map(|(_, severity, missing, message)| {
                let mut issue = self.issue(
                    "has_stops",
                    *severity,
                    message.to_string(),
                    &[],
                    json!({ "missing": missing }),
                );
                if *missing == "stop_positions" {
                    issue.drift = Some(Drift::Relaxed);
                }
                issue
            })
            .collect()
    }

    /// every stop member with the member listed right after it
    fn stops_with_next(&self) -> impl Iterator<Item = (&'a Member, Option<&'a Member>)> {
        let members = &self.relation.members;
        (0..members.len())
            .filter(move |&i| is_stop(&members[i]))
            .map(move |i| (&members[i], members.get(i + 1)))
    }

    fn stop_platform_pairs(&self) -> Vec<Issue> {
        self.stops_with_next()
            .filter(|(_, next)| !next.is_some_and(is_platform))
            .map(|(stop, _)| {
                self.issue(
                    "stop_platform_pairs",
                    Severity::Warning,
                    format!("stop {} is not followed by its platform", stop.id),
                    &[stop],
                    json!({}),
                )
            })
            .collect()
    }

    fn stop_platform_pairs_near(&self) -> Vec<Issue> {
        let max = self.options.stop_platform_pairs_near_max_distance_m;
        self.stops_with_next()
            .filter_map(|(stop, next)| {
                let platform = next.filter(|m| is_platform(m))?;
                let stop_node = self.node(stop)?;
                let platform_nodes = self.nodes(platform).into_iter();
                let distance = platform_nodes
                    .map(|n| dist_haversine(stop_node, n))
                    .min_by(f64::total_cmp)?;
                (distance > max).then(|| {
                    self.issue(
                        "stop_platform_pairs_near",
                        Severity::Info,
                        format!(
                            "stop {} is {:.0} m away from its platform {}",
                            stop.id, distance, platform.id
                        ),
                        &[stop, platform],
                        json!({ "distance_m": meters(distance) }),
                    )
                })
            })
            .collect()
    }

    // stops

    fn stop_tags(&self) -> Vec<Issue> {
        self.stops_and_platforms()
            .into_iter()
            .filter_map(|m| {
                let tags = self.tags(m)?;
                let (expected, legacy) = if is_stop(m) {
                    ("stop_position", LEGACY_STOP_TAGS)
                } else {
                    ("platform", LEGACY_PLATFORM_TAGS)
                };
                let value = tag(tags, "public_transport");
                if value == Some(expected) {
                    return None;
                }
                let is_legacy =
                    value.is_none() && legacy.iter().any(|(k, v)| tag(tags, k) == Some(v));
                let (severity, only) = match is_legacy {
                    true => (Severity::Warning, " (it only has a legacy tag)"),
                    false => (Severity::Error, ""),
                };
                Some(self.issue(
                    "stop_tags",
                    severity,
                    format!(
                        "{} {} with role \"{}\" is not public_transport={expected}{only}",
                        m.osm_type.as_str(),
                        m.id,
                        m.role
                    ),
                    &[m],
                    json!({ "role": m.role, "public_transport": value }),
                ))
            })
            .collect()
    }

    fn stop_mode(&self) -> Vec<Issue> {
        if self.mode.is_empty() {
            return Vec::new();
        }
        let stops = self.stops.iter();
        stops
            .filter(|m| {
                self.tags(m).is_some_and(|tags| {
                    tag(tags, "public_transport") == Some("stop_position")
                        && tag(tags, self.mode) != Some("yes")
                })
            })
            .map(|m| {
                self.issue(
                    "stop_mode",
                    Severity::Warning,
                    format!("stop {} is not tagged {}=yes", m.id, self.mode),
                    &[m],
                    json!({ "key": self.mode }),
                )
            })
            .collect()
    }

    fn needs_ways(&self) -> Result<(), String> {
        match self.has_itinerary_ways() {
            true => Ok(()),
            false => Err(HAS_WAYS_FAILED.to_string()),
        }
    }

    fn stops_on_ways(&self) -> Outcome {
        self.needs_ways()?;
        let stops = self.stops.iter();
        Ok(stops
            .filter(|m| {
                self.node(m)
                    .is_some_and(|n| !self.way_nodes.contains(&n.id))
            })
            .map(|m| {
                self.issue(
                    "stops_on_ways",
                    Severity::Error,
                    format!("stop {} is not a node of a way of the route", m.id),
                    &[m],
                    json!({}),
                )
            })
            .collect())
    }

    fn platforms_off_ways(&self) -> Outcome {
        self.needs_ways()?;
        let platforms = self.platforms.iter();
        Ok(platforms
            .filter_map(|m| {
                let node = self.node(m).filter(|n| self.way_nodes.contains(&n.id))?;
                let way = self.ways.iter().find(|w| w.nodes.contains(node))?;
                Some(self.issue(
                    "platforms_off_ways",
                    Severity::Warning,
                    format!("platform {} is a node of way {} of the route", m.id, way.id),
                    &[m],
                    json!({ "way": way.id }),
                ))
            })
            .collect())
    }

    /// the itinerary ways as members, each one once
    fn distinct_ways(&self) -> Vec<(&'a Way, Member)> {
        let mut seen = FxHashSet::default();
        let ways = self.ways.iter().filter(|w| seen.insert(w.id));
        ways.map(|w| (*w, way_member(w))).collect()
    }

    fn ways_not_platforms(&self) -> Vec<Issue> {
        self.distinct_ways()
            .iter()
            .filter_map(|(way, member)| {
                let mut platform_tags = PLATFORM_WAY_TAGS.iter();
                let (key, value) = platform_tags.find(|(k, v)| tag(&way.tags, k) == Some(v))?;
                Some(self.issue(
                    "ways_not_platforms",
                    Severity::Error,
                    format!(
                        "way {} is a platform ({key}={value}) but is listed as a way of the route",
                        way.id
                    ),
                    &[member],
                    json!({ "key": key, "value": value }),
                ))
            })
            .collect()
    }

    /// whether the way at `index` is travelled in the direction of its nodes, told by
    /// the neighbouring way it connects to at only one of its ends
    fn travelled_forward(&self, index: usize) -> Option<bool> {
        let way = self.ways[index];
        if is_closed(way) || way.nodes.len() < 2 {
            return None;
        }
        let (first, last) = (way.nodes[0].id, way.nodes[way.nodes.len() - 1].id);
        let ends_on = |other: &Way| (links_at(other, first), links_at(other, last));
        let previous = index.checked_sub(1).map(|i| ends_on(self.ways[i]));
        let next = self.ways.get(index + 1).map(|w| ends_on(w));
        match (previous, next) {
            (Some((true, false)), _) => Some(true),
            (Some((false, true)), _) => Some(false),
            (_, Some((false, true))) => Some(true),
            (_, Some((true, false))) => Some(false),
            _ => None,
        }
    }

    /// ids of the nodes met walking the itinerary ways in member order
    fn walk(&self) -> Vec<u64> {
        let mut walked: Vec<u64> = Vec::new();
        for (i, way) in self.ways.iter().enumerate() {
            let mut ids: Vec<u64> = way.nodes.iter().map(|n| n.id).collect();
            let at = walked.last().copied();
            if is_closed(way) {
                // round the way from where it is entered to where the next way leaves it
                ids.pop();
                let entry = at.and_then(|at| ids.iter().position(|id| *id == at));
                ids.rotate_left(entry.unwrap_or(0));
                let next = self.ways.get(i + 1);
                let exit = next.and_then(|n| ids[1..].iter().position(|id| links_at(n, *id)));
                match exit {
                    Some(exit) => ids.truncate(exit + 2),
                    None => ids.push(ids[0]),
                }
            } else {
                let forward = self
                    .travelled_forward(i)
                    .unwrap_or(at != ids.last().copied());
                if !forward {
                    ids.reverse();
                }
            }
            walked.extend(ids);
        }
        walked
    }

    fn stops_order(&self) -> Outcome {
        for (check, outcome) in [
            ("ways_connected", self.ways_connected()),
            ("ways_sorted", self.ways_sorted()),
        ] {
            if !outcome?.is_empty() {
                return Err(format!("{check} failed"));
            }
        }
        let walked = self.walk();
        let mut at = 0;
        let mut issues = Vec::new();
        for stop in &self.stops {
            let on_ways = self.node(stop).is_some() && self.way_nodes.contains(&stop.id);
            if !on_ways {
                continue;
            }
            match walked[at..].iter().position(|id| *id == stop.id) {
                Some(ahead) => at += ahead,
                None => issues.push(self.issue(
                    "stops_order",
                    Severity::Warning,
                    format!("stop {} is met before the stops listed before it", stop.id),
                    &[stop],
                    json!({}),
                )),
            }
        }
        Ok(issues)
    }

    fn route_ends_at_stops(&self) -> Outcome {
        let stops: Vec<&Member> = self
            .stops
            .iter()
            .filter(|m| self.node(m).is_some())
            .copied()
            .collect();
        if self.stops.is_empty() {
            return Err(HAS_STOPS_FAILED.to_string());
        }
        self.needs_ways()?;
        let mut ends = vec![("first", stops.first(), self.ways.first())];
        if stops.len() > 1 {
            ends.push(("last", stops.last(), self.ways.last()));
        }
        let mut issues = Vec::new();
        for (end, stop, way) in ends {
            let (Some(stop), Some(way)) = (stop, way) else {
                continue;
            };
            if !way.nodes.iter().any(|n| n.id == stop.id) {
                issues.push(self.issue(
                    "route_ends_at_stops",
                    Severity::Warning,
                    format!(
                        "the {end} way {} does not contain the {end} stop {}",
                        way.id, stop.id
                    ),
                    &[stop, &way_member(way)],
                    json!({ "end": end }),
                ));
            }
        }
        Ok(issues)
    }

    /// meters from a node to the nearest itinerary way, or `within` or less when it is
    /// not further than that
    fn distance_to_ways(&self, node: &Node, within: f64) -> f64 {
        if self.way_nodes.contains(&node.id) {
            return 0.0;
        }
        let local = local_to(node);
        let mut nearest = f64::INFINITY;
        for way in &self.ways {
            if way.nodes.len() == 1 {
                nearest = nearest.min(dist_haversine(node, &way.nodes[0]));
            }
            for step in way.nodes.windows(2) {
                let (a, b) = (local(&step[0]), local(&step[1]));
                if !is_far(a, b, nearest) {
                    nearest = nearest.min(segment_distance(a, b));
                }
                if nearest <= within {
                    return nearest;
                }
            }
        }
        nearest
    }

    fn stops_near_route(&self) -> Outcome {
        self.needs_ways()?;
        let max = self.options.stops_near_route_max_distance_m;
        Ok(self
            .stops_and_platforms()
            .into_iter()
            .filter_map(|m| {
                let nodes = self.nodes(m).into_iter();
                let distance = nodes
                    .map(|n| self.distance_to_ways(n, max))
                    .min_by(f64::total_cmp)?;
                (distance > max && distance.is_finite()).then(|| {
                    self.issue(
                        "stops_near_route",
                        Severity::Info,
                        format!(
                            "{} {} is {:.0} m away from the route",
                            m.role, m.id, distance
                        ),
                        &[m],
                        json!({ "distance_m": meters(distance) }),
                    )
                })
            })
            .collect())
    }

    fn entry_exit_roles(&self) -> Vec<Issue> {
        let stops = self.stops_and_platforms();
        let ends = [
            (stops.first(), "_exit_only", "first"),
            (stops.last(), "_entry_only", "last"),
        ];
        ends.iter()
            .filter_map(|(stop, suffix, end)| {
                let stop = stop.filter(|m| m.role.ends_with(suffix))?;
                Some(self.issue(
                    "entry_exit_roles",
                    Severity::Info,
                    format!("the {end} stop has the role {}", stop.role),
                    &[stop],
                    json!({ "role": stop.role }),
                ))
            })
            .collect()
    }

    // ways

    /// for every itinerary way, the index of the first way of the group it is
    /// connected to through shared nodes
    fn groups(&self) -> Vec<usize> {
        let mut group: Vec<usize> = (0..self.ways.len()).collect();
        let mut on_way: FxHashMap<u64, usize> = FxHashMap::default();
        for (i, way) in self.ways.iter().enumerate() {
            for node in &way.nodes {
                let (a, b) = (group[i], group[*on_way.entry(node.id).or_insert(i)]);
                if a != b {
                    let (from, to) = (a.max(b), a.min(b));
                    group
                        .iter_mut()
                        .filter(|g| **g == from)
                        .for_each(|g| *g = to);
                }
            }
        }
        group
    }

    fn ways_connected(&self) -> Outcome {
        self.needs_ways()?;
        let group = self.groups();
        let size = |g: usize| group.iter().filter(|other| **other == g).count();
        // the rest of the route is the group with most ways, the first one on a tie
        let mut detached: Vec<usize> = (0..group.len()).filter(|&i| group[i] == i).collect();
        let main = detached
            .iter()
            .copied()
            .max_by_key(|&g| (size(g), usize::MAX - g));
        detached.retain(|g| Some(*g) != main);
        let ends = |i: usize| {
            let nodes = &self.ways[i].nodes;
            [&nodes[0], &nodes[nodes.len() - 1]]
        };
        let distance = |a: usize, b: usize| {
            let pairs = ends(a).map(|p| ends(b).map(|q| dist_haversine(p, q)));
            pairs
                .iter()
                .flatten()
                .copied()
                .fold(f64::INFINITY, f64::min)
        };
        let issues = detached.iter().filter_map(|&g| {
            let inside = (0..group.len()).filter(|&i| group[i] == g);
            let pairs = inside.flat_map(|a| {
                let outside = (0..group.len()).filter(|&b| group[b] != g);
                outside.map(move |b| (a, b))
            });
            let (a, b, gap) = pairs
                .map(|(a, b)| (a, b, distance(a, b)))
                .min_by(|x, y| x.2.total_cmp(&y.2))?;
            let (a, b) = (a.min(b), a.max(b));
            Some(self.issue(
                "ways_connected",
                Severity::Error,
                format!(
                    "way {} is not connected to way {}: {:.0} m apart",
                    self.ways[a].id, self.ways[b].id, gap
                ),
                &[&way_member(self.ways[a]), &way_member(self.ways[b])],
                json!({ "distance_m": meters(gap) }),
            ))
        });
        Ok(issues.collect())
    }

    fn ways_sorted(&self) -> Outcome {
        self.needs_ways()?;
        let group = self.groups();
        let mut issues = Vec::new();
        for i in 1..self.ways.len() {
            let (a, b) = (self.ways[i - 1], self.ways[i]);
            if group[i - 1] != group[i] || connect(a, b) {
                continue;
            }
            let touch = a.nodes.iter().any(|n| b.nodes.contains(n));
            let (reason, message) = match touch {
                true => ("not_at_way_end", "does not continue from an end of"),
                false => ("not_adjacent", "does not continue from"),
            };
            issues.push(self.issue(
                "ways_sorted",
                Severity::Error,
                format!("way {} {message} way {}", b.id, a.id),
                &[&way_member(a), &way_member(b)],
                json!({ "reason": reason }),
            ));
        }
        Ok(issues)
    }

    fn oneway_direction(&self) -> Outcome {
        self.needs_ways()?;
        if !self.relation.follows_oneways() {
            return Ok(Vec::new());
        }
        let mut issues = Vec::new();
        for (i, way) in self.ways.iter().enumerate() {
            let (Some((allowed, oneway)), Some(travelled)) =
                (way.oneway(), self.travelled_forward(i))
            else {
                continue;
            };
            if allowed != travelled {
                issues.push(self.issue(
                    "oneway_direction",
                    Severity::Info,
                    format!("way {} is travelled against its one-way direction", way.id),
                    &[&way_member(way)],
                    json!({ "oneway": oneway }),
                ));
            }
        }
        Ok(issues)
    }

    fn way_types(&self) -> Vec<Issue> {
        let key = match self.mode {
            "bus" | "trolleybus" => "highway",
            "ferry" => "route",
            "aerialway" => "aerialway",
            mode if RAIL_ROUTES.contains(&mode) => "railway",
            _ => return Vec::new(),
        };
        self.distinct_ways()
            .iter()
            .filter_map(|(way, member)| {
                let value = tag(&way.tags, key);
                let fits = match (key, value) {
                    (_, None | Some("construction" | "proposed")) => false,
                    ("route", Some(value)) => value == "ferry",
                    _ => true,
                };
                (!fits).then(|| {
                    let found = match value {
                        Some(value) => format!("is {key}={value}"),
                        None => format!("has no {key} tag"),
                    };
                    self.issue(
                        "way_types",
                        Severity::Info,
                        format!("way {} {found} on a {} route", way.id, self.mode),
                        &[member],
                        json!({ "key": key, "value": value }),
                    )
                })
            })
            .collect()
    }

    fn way_access(&self) -> Vec<Issue> {
        if !matches!(self.mode, "bus" | "trolleybus") {
            return Vec::new();
        }
        self.distinct_ways()
            .iter()
            .filter_map(|(way, member)| {
                let allowed = ["bus", "psv"].iter().any(|k| {
                    matches!(tag(&way.tags, k), Some("yes" | "designated" | "permissive"))
                });
                let closed = |key: &&&str| matches!(tag(&way.tags, key), Some("no" | "private"));
                let keys = ["access", "vehicle", "motor_vehicle"];
                let key = *keys.iter().find(closed).filter(|_| !allowed)?;
                let value = tag(&way.tags, key);
                Some(self.issue(
                    "way_access",
                    Severity::Info,
                    format!(
                        "way {} is {key}={} and does not allow buses",
                        way.id,
                        value.unwrap_or("")
                    ),
                    &[member],
                    json!({ "key": key, "value": value }),
                ))
            })
            .collect()
    }

    // checks other tools have

    fn route_multiple_masters(&self) -> Vec<Issue> {
        let masters: Vec<u64> = self.relation.route_masters.iter().map(|m| m.id).collect();
        if masters.len() < 2 {
            return Vec::new();
        }
        vec![self.issue(
            "route_multiple_masters",
            Severity::Warning,
            format!(
                "the route is a member of {} route_master relations",
                masters.len()
            ),
            &[],
            json!({ "route_masters": masters }),
        )]
    }

    fn route_master_tags(&self) -> Outcome {
        let masters = &self.relation.route_masters;
        if masters.is_empty() {
            return Err("route_master failed".to_string());
        }
        let keys = [
            ("route", "route_master"),
            ("network", "network"),
            ("operator", "operator"),
            ("ref", "ref"),
            ("colour", "colour"),
        ];
        let mut issues = Vec::new();
        for master in masters {
            for (key, master_key) in keys {
                let value = tag(&self.relation.tags, key);
                let master_value = tag(&master.tags, master_key);
                if value.is_none() || master_value.is_none() || value == master_value {
                    continue;
                }
                let (value, master_value) = (value.unwrap_or(""), master_value.unwrap_or(""));
                issues.push(self.issue(
                    "route_master_tags",
                    Severity::Warning,
                    format!(
                        "{key} is \"{value}\" but route_master {} has {master_key}=\"{master_value}\"",
                        master.id
                    ),
                    &[],
                    json!({
                        "key": key,
                        "value": value,
                        "route_master": master.id,
                        "route_master_value": master_value,
                    }),
                ));
            }
        }
        Ok(issues)
    }

    fn name_format(&self) -> Outcome {
        let tags = &self.relation.tags;
        let Some(name) = tag(tags, "name") else {
            return Err("recommended_tags failed".to_string());
        };
        let issue = |reason: &str, message: String| {
            self.issue(
                "name_format",
                self.relaxed(),
                message,
                &[],
                json!({ "reason": reason }),
            )
        };
        let arrows = |text: &str| -> Vec<(usize, usize)> {
            let found = ARROWS.iter().flat_map(|a| text.match_indices(a));
            let mut found: Vec<(usize, usize)> = found.map(|(at, a)| (at, a.len())).collect();
            found.sort_unstable();
            found
        };
        // the form is only asked for with `strict_2011`: `name` is the name of the route
        let form = || {
            let message = "name is not like \"<ref>: <from> => <to>\"".to_string();
            let strict = self.options.strict_2011;
            Ok(strict.then(|| issue("form", message)).into_iter().collect())
        };
        if name.contains("<=>") || name.contains("==>") {
            return form();
        }
        let first_arrow = arrows(name).first().map(|a| a.0);
        let Some(colon) = first_arrow.and_then(|at| name[..at].rfind(':')) else {
            return form();
        };
        let (prefix, itinerary) = (&name[..colon], &name[colon + 1..]);
        let mut parts = Vec::new();
        let mut from = 0;
        for (at, length) in arrows(itinerary) {
            parts.push(itinerary[from..at].trim());
            from = at + length;
        }
        parts.push(itinerary[from..].trim());

        let mut issues = Vec::new();
        if let Some(reference) = tag(tags, "ref").filter(|r| !prefix.contains(r)) {
            let message = format!("ref \"{reference}\" is not in the name before the colon");
            issues.push(issue("ref", message));
        }
        let ends = [("from", parts[0]), ("to", parts[parts.len() - 1])];
        for (key, part) in ends {
            if let Some(value) = tag(tags, key).filter(|v| !names_match(v, part)) {
                let message = format!("{key} is \"{value}\" but the name has \"{part}\"");
                issues.push(issue(key, message));
            }
        }
        Ok(issues)
    }

    fn platform_mode(&self) -> Vec<Issue> {
        if !matches!(self.mode, "bus" | "coach" | "tram" | "share_taxi") {
            return Vec::new();
        }
        let platforms = self.platforms.iter();
        platforms
            .filter(|m| {
                self.tags(m).is_some_and(|tags| {
                    tag(tags, "public_transport") == Some("platform")
                        && tag(tags, self.mode) != Some("yes")
                        && !(self.mode == "bus" && tag(tags, "highway") == Some("bus_stop"))
                })
            })
            .map(|m| {
                self.issue(
                    "platform_mode",
                    Severity::Info,
                    format!("platform {} is not tagged {}=yes", m.id, self.mode),
                    &[m],
                    json!({ "key": self.mode }),
                )
            })
            .collect()
    }

    /// the ways can be walked in member order as one line
    fn needs_one_line(&self) -> Result<(), String> {
        for (check, outcome) in [
            ("ways_connected", self.ways_connected()),
            ("ways_sorted", self.ways_sorted()),
        ] {
            if !outcome?.is_empty() {
                return Err(format!("{check} failed"));
            }
        }
        Ok(())
    }

    /// the nodes met walking the itinerary ways in member order
    fn path(&self) -> Vec<&'a Node> {
        let ways = self.ways.iter();
        let nodes: FxHashMap<u64, &Node> = ways
            .flat_map(|w| w.nodes.iter().map(|n| (n.id, n)))
            .collect();
        self.walk().iter().map(|id| nodes[id]).collect()
    }

    /// every time the `path` passes by the `node`: the index of the segment of the
    /// path nearest to it, how far along that segment, and the side the node is on
    /// (positive on the left). A path that goes and comes back along the same street
    /// without getting away from the node has a segment for each way, both as near
    fn passes(&self, path: &[&Node], node: &Node) -> Vec<(usize, f64, f64)> {
        let local = local_to(node);
        let mut passes = Vec::new();
        let mut nearest = Vec::new();
        let mut nearest_m = f64::INFINITY;
        for (i, step) in path.windows(2).enumerate() {
            let (a, b) = (local(step[0]), local(step[1]));
            let located = (!is_far(a, b, PLATFORM_NEAR_M)).then(|| locate(a, b));
            let Some((distance, along, side)) = located.filter(|l| l.0 <= PLATFORM_NEAR_M) else {
                passes.append(&mut nearest);
                nearest_m = f64::INFINITY;
                continue;
            };
            // the node where two ways meet is twice in the path: it has no sides
            if step[0].id == step[1].id {
                continue;
            }
            if distance < nearest_m - SAME_DISTANCE_M {
                nearest.clear();
            }
            if distance < nearest_m + SAME_DISTANCE_M {
                nearest.push((i, along, side));
                nearest_m = nearest_m.min(distance);
            }
        }
        passes.append(&mut nearest);
        passes
    }

    fn ways_end_at_stops(&self) -> Outcome {
        let stops: Vec<&Member> = self
            .stops
            .iter()
            .filter(|m| self.node(m).is_some())
            .copied()
            .collect();
        if self.stops.is_empty() {
            return Err(HAS_STOPS_FAILED.to_string());
        }
        self.needs_ways()?;
        self.needs_one_line()?;
        let walked = self.walk();
        let mut ends = vec![("first", stops.first(), self.ways.first(), walked.first())];
        if stops.len() > 1 {
            ends.push(("last", stops.last(), self.ways.last(), walked.last()));
        }
        let mut issues = Vec::new();
        for (end, stop, way, node) in ends {
            let (Some(stop), Some(way), Some(node)) = (stop, way, node) else {
                continue;
            };
            // route_ends_at_stops reports a stop that is not on the way
            let on_way = way.nodes.iter().any(|n| n.id == stop.id);
            let at_end = match self.ways.len() {
                1 => links_at(way, stop.id),
                _ => is_closed(way) || *node == stop.id,
            };
            if on_way && !at_end {
                issues.push(self.issue(
                    "ways_end_at_stops",
                    Severity::Info,
                    format!(
                        "the {end} way {} goes on beyond the {end} stop {}",
                        way.id, stop.id
                    ),
                    &[stop, &way_member(way)],
                    json!({ "end": end }),
                ));
            }
        }
        Ok(issues)
    }

    fn ways_end_near_platforms(&self) -> Outcome {
        if self.platforms.len() < 2 {
            return Err(HAS_STOPS_FAILED.to_string());
        }
        self.needs_ways()?;
        self.needs_one_line()?;
        if self.ways.len() < 2 {
            return Ok(Vec::new());
        }
        let max = self.options.ways_end_near_platforms_max_distance_m;
        let path = self.path();
        let platforms = &self.platforms;
        let ends = [
            ("first", platforms[0], self.ways[0], path[0]),
            (
                "last",
                platforms[platforms.len() - 1],
                self.ways[self.ways.len() - 1],
                path[path.len() - 1],
            ),
        ];
        let mut issues = Vec::new();
        for (end, platform, way, node) in ends {
            let nodes = self.nodes(platform).into_iter();
            let distance = nodes
                .map(|n| dist_haversine(n, node))
                .min_by(f64::total_cmp);
            let Some(distance) = distance.filter(|d| *d > max && !is_closed(way)) else {
                continue;
            };
            issues.push(self.issue(
                "ways_end_near_platforms",
                Severity::Info,
                format!(
                    "the end of the {end} way {} is {:.0} m away from the {end} platform {}",
                    way.id, distance, platform.id
                ),
                &[platform, &way_member(way)],
                json!({ "end": end, "distance_m": meters(distance) }),
            ));
        }
        Ok(issues)
    }

    fn platforms_order(&self) -> Outcome {
        self.needs_ways()?;
        self.needs_one_line()?;
        let path = self.path();
        let mut at = (0, 0.0);
        let mut issues = Vec::new();
        for platform in &self.platforms {
            let Some(node) = self.node(platform) else {
                continue;
            };
            let passes = self.passes(&path, node);
            let mut ahead = passes.iter().map(|p| (p.0, p.1)).filter(|p| *p >= at);
            match ahead.next() {
                Some(position) => at = position,
                None if passes.is_empty() => {}
                None => issues.push(self.issue(
                    "platforms_order",
                    Severity::Warning,
                    format!(
                        "platform {} is passed before the platforms listed before it",
                        platform.id
                    ),
                    &[platform],
                    json!({}),
                )),
            }
        }
        Ok(issues)
    }

    fn platforms_side(&self) -> Outcome {
        if !ROAD_ROUTES.contains(&self.mode) {
            return Ok(Vec::new());
        }
        self.needs_ways()?;
        self.needs_one_line()?;
        let path = self.path();
        let (expected, wrong) = match self.options.platforms_side_driving_side {
            DrivingSide::Right => ("right", "left"),
            DrivingSide::Left => ("left", "right"),
        };
        let is_wrong = |side: f64| match wrong {
            "left" => side > 0.0,
            _ => side < 0.0,
        };
        // the route can start and end on either side of its first and last platform
        let between = self.platforms.len().saturating_sub(2);
        let mut issues = Vec::new();
        for platform in self.platforms.iter().skip(1).take(between) {
            let Some(node) = self.node(platform) else {
                continue;
            };
            let passes = self.passes(&path, node);
            if !passes.is_empty() && passes.iter().all(|p| is_wrong(p.2)) {
                issues.push(self.issue(
                    "platforms_side",
                    Severity::Info,
                    format!(
                        "platform {} is on the {wrong} of the route, vehicles stop on the {expected}",
                        platform.id
                    ),
                    &[platform],
                    json!({ "side": wrong }),
                ));
            }
        }
        Ok(issues)
    }

    fn way_suitable(&self) -> Vec<Issue> {
        if !matches!(self.mode, "bus" | "trolleybus") {
            return Vec::new();
        }
        let allows_buses = |way: &Way| {
            let keys = [self.mode, "psv", "motor_vehicle", "vehicle", "access"];
            let open = |key: &&str| tag(&way.tags, key).is_some_and(|v| ACCESS_OPEN.contains(&v));
            keys.iter().any(open)
        };
        self.distinct_ways()
            .iter()
            .filter_map(|(way, member)| {
                let highway = tag(&way.tags, "highway");
                let service = tag(&way.tags, "service");
                let vehicles = ["psv", "bus", "trolleybus", "coach", "share_taxi"];
                let named = |key: &&&str| tag(&way.tags, key).is_some_and(|v| vehicles.contains(&v));
                let access_key = ["access", "vehicle", "motor_vehicle"].iter().find(named);
                let (reason, key, value) = match (highway, service, access_key) {
                    (Some(highway), _, _)
                        if NO_VEHICLE_HIGHWAYS.contains(&highway) && !allows_buses(way) =>
                    {
                        ("highway", "highway", highway)
                    }
                    (Some("service"), Some(service), _) if MINOR_SERVICE.contains(&service) => {
                        ("service", "service", service)
                    }
                    (_, _, Some(key)) if !allows_buses(way) => {
                        ("access_value", *key, tag(&way.tags, key)?)
                    }
                    _ => return None,
                };
                let message = match reason {
                    "highway" => format!("way {} is {key}={value} and does not allow buses", way.id),
                    "service" => format!("way {} is a service={value} road", way.id),
                    _ => format!(
                        "way {} has {key}={value}: a vehicle is not an access value, use {key}=no and {value}=yes",
                        way.id
                    ),
                };
                Some(self.issue(
                    "way_suitable",
                    Severity::Info,
                    message,
                    &[member],
                    json!({ "reason": reason, "key": key, "value": value }),
                ))
            })
            .collect()
    }

    fn way_barriers(&self) -> Vec<Issue> {
        let keys = [
            self.mode,
            "psv",
            "motorcar",
            "motor_vehicle",
            "vehicle",
            "access",
        ];
        // the tag that closes the barrier, or the barrier itself; None when it is open
        let closed_by = |node: &'a Node| -> Option<(&str, &'a str)> {
            let barrier = tag(&node.tags, "barrier")?;
            let access = keys.iter().find_map(|key| {
                let value = tag(&node.tags, key)?;
                let open = ACCESS_OPEN.contains(&value) || (*key == "psv" && value == "private");
                let closed = matches!(value, "no" | "private");
                (open || closed).then_some((*key, value, open))
            });
            match access {
                Some((_, _, true)) => None,
                Some((key, value, false)) => Some((key, value)),
                None if OPEN_BARRIERS.contains(&barrier) => None,
                None => Some(("barrier", barrier)),
            }
        };
        let mut seen = FxHashSet::default();
        let mut issues = Vec::new();
        for (way, member) in self.distinct_ways() {
            for node in way.nodes.iter().filter(|n| seen.insert(n.id)) {
                let Some((key, value)) = closed_by(node) else {
                    continue;
                };
                let barrier = tag(&node.tags, "barrier");
                issues.push(self.issue(
                    "way_barriers",
                    Severity::Info,
                    format!(
                        "node {} of way {} is barrier={} and closed to the route by {key}={value}",
                        node.id,
                        way.id,
                        barrier.unwrap_or("")
                    ),
                    &[&member],
                    json!({ "node": node.id, "barrier": barrier, "key": key, "value": value }),
                ));
            }
        }
        issues
    }
}

fn way_member(way: &Way) -> Member {
    Member {
        osm_type: OsmType::Way,
        id: way.id,
        role: way.role.clone(),
    }
}

/// Checks a route relation against PTv2. Every check of [`CHECKS`] gets an entry in
/// the report, in that order
pub fn check(relation: &Relation, options: &CheckOptions) -> Report {
    let route = Route::new(relation, options);
    let mut report = Report::default();
    for (id, group, category) in CHECKS {
        let mut check = Check::new(id, Some(group), Some(category), None);
        check.drift = drift_of(id);
        if !options.is_enabled(id) {
            report.skip(check, "disabled");
            continue;
        }
        match route.run(id) {
            Ok(issues) => report.add(check, issues),
            Err(reason) => report.skip(check, &reason),
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::relation::{RouteMaster, Tags};
    use crate::parser::report::Status;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn tags(pairs: &[(&str, &str)]) -> Tags {
        let pairs = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string()));
        Arc::new(pairs.collect::<HashMap<_, _>>())
    }

    fn node(id: u64, lat: f64, lon: f64) -> Node {
        Node {
            id,
            tags: tags(&[]),
            lat,
            lon,
            role: String::new(),
        }
    }

    /// A member of the route under test
    #[derive(Clone)]
    enum M {
        Node(Node),
        Way(Way),
        Relation(u64, &'static str),
    }

    /// A route under test: `good()` passes every check, the tests break it in one place
    struct Fixture {
        tags: Vec<(&'static str, &'static str)>,
        members: Vec<M>,
        in_route_master: bool,
        route_masters: Vec<RouteMaster>,
    }

    fn stop(id: u64, lon: f64, name: &str) -> M {
        M::Node(Node {
            tags: tags(&[
                ("public_transport", "stop_position"),
                ("bus", "yes"),
                ("name", name),
            ]),
            role: "stop".to_string(),
            ..node(id, 0.0, lon)
        })
    }

    fn platform(id: u64, lon: f64, name: &str) -> M {
        M::Node(Node {
            tags: tags(&[
                ("public_transport", "platform"),
                ("bus", "yes"),
                ("name", name),
            ]),
            role: "platform".to_string(),
            ..node(id, 0.0001, lon)
        })
    }

    /// a street along the equator through the nodes `ids`: node 11 is at lon 0,
    /// each next id 0.001 degrees (111 m) to the east
    fn way(id: u64, ids: &[u64]) -> M {
        way_tagged(id, ids, &[("highway", "residential")])
    }

    fn way_tagged(id: u64, ids: &[u64], way_tags: &[(&str, &str)]) -> M {
        M::Way(Way {
            id,
            tags: tags(way_tags),
            info: tags(&[]),
            nodes: ids
                .iter()
                .map(|id| node(*id, 0.0, (*id as f64 - 11.0) / 1000.0))
                .collect(),
            role: String::new(),
        })
    }

    fn with_role(member: M, role: &str) -> M {
        match member {
            M::Node(node) => M::Node(Node {
                role: role.to_string(),
                ..node
            }),
            M::Way(way) => M::Way(Way {
                role: role.to_string(),
                ..way
            }),
            relation => relation,
        }
    }

    fn with_tags(member: M, new_tags: &[(&str, &str)]) -> M {
        match member {
            M::Node(node) => M::Node(Node {
                tags: tags(new_tags),
                ..node
            }),
            M::Way(way) => M::Way(Way {
                tags: tags(new_tags),
                ..way
            }),
            relation => relation,
        }
    }

    /// stop 11 "A" and its platform 101, stop 13 "B" and its platform 103,
    /// then way 1 (nodes 11, 12) and way 2 (nodes 12, 13)
    fn good() -> Fixture {
        Fixture {
            tags: vec![
                ("type", "route"),
                ("route", "bus"),
                ("name", "Bus 1: A => B"),
                ("from", "A"),
                ("to", "B"),
                ("ref", "1"),
                ("operator", "Operator"),
                ("network", "Network"),
                ("public_transport:version", "2"),
                ("opening_hours", "Mo-Su 06:00-22:00"),
                ("interval", "10"),
            ],
            members: vec![
                stop(11, 0.0, "A"),
                platform(101, 0.0, "A"),
                stop(13, 0.002, "B"),
                platform(103, 0.002, "B"),
                way(1, &[11, 12]),
                way(2, &[12, 13]),
            ],
            in_route_master: true,
            route_masters: vec![RouteMaster {
                id: 2,
                tags: tags(&[
                    ("type", "route_master"),
                    ("route_master", "bus"),
                    ("ref", "1"),
                    ("operator", "Operator"),
                    ("network", "Network"),
                ]),
                info: tags(&[]),
                members: Vec::new(),
                checker: None,
            }],
        }
    }

    impl Fixture {
        fn without_tag(mut self, key: &str) -> Self {
            self.tags.retain(|(k, _)| *k != key);
            self
        }

        fn tag(mut self, key: &'static str, value: &'static str) -> Self {
            self = self.without_tag(key);
            self.tags.push((key, value));
            self
        }

        /// replaces the member at `index`
        fn set(mut self, index: usize, member: M) -> Self {
            self.members[index] = member;
            self
        }

        fn remove(mut self, index: usize) -> Self {
            self.members.remove(index);
            self
        }

        fn push(mut self, member: M) -> Self {
            self.members.push(member);
            self
        }

        fn relation(&self) -> Relation {
            let mut relation = Relation {
                id: 1,
                tags: tags(&self.tags),
                info: tags(&[]),
                ways: Vec::new(),
                stops: Vec::new(),
                members: Vec::new(),
                in_route_master: self.in_route_master,
                route_masters: self.route_masters.clone(),
                stop_area_ids: Vec::new(),
            };
            for member in &self.members {
                let (osm_type, id, role) = match member {
                    M::Node(node) => {
                        relation.stops.push(node.clone());
                        (OsmType::Node, node.id, node.role.clone())
                    }
                    M::Way(way) => {
                        relation.ways.push(way.clone());
                        (OsmType::Way, way.id, way.role.clone())
                    }
                    M::Relation(id, role) => (OsmType::Relation, *id, role.to_string()),
                };
                relation.members.push(Member { osm_type, id, role });
            }
            relation
        }

        fn check(&self) -> Report {
            check(&self.relation(), &CheckOptions::default())
        }

        fn check_strict(&self) -> Report {
            let options = CheckOptions {
                strict_2011: true,
                ..CheckOptions::default()
            };
            check(&self.relation(), &options)
        }
    }

    fn status(report: &Report, id: &str) -> Status {
        report.check(id).unwrap().status.clone()
    }

    fn skipped(reason: &str) -> Status {
        Status::Skipped(reason.to_string())
    }

    /// the only issue of the check `id`
    fn issue<'a>(report: &'a Report, id: &'a str) -> &'a Issue {
        let issues: Vec<&Issue> = report.issues_of(id).collect();
        assert_eq!(issues.len(), 1, "issues of {}: {:?}", id, issues);
        issues[0]
    }

    /// (type, id) of the elements of an issue
    fn elements(issue: &Issue) -> Vec<(&'static str, u64)> {
        let elements = issue.elements.iter();
        elements.map(|e| (e.osm_type.as_str(), e.id)).collect()
    }

    /// asserts the check `id` has the `status` and one issue, about the `expected`
    /// elements, and returns it
    fn fails<'a>(
        report: &'a Report,
        id: &'a str,
        expected_status: Status,
        expected: &[(&'static str, u64)],
    ) -> &'a Issue {
        assert_eq!(status(report, id), expected_status);
        let issue = issue(report, id);
        assert_eq!(elements(issue), expected);
        assert_eq!(Status::from(issue.severity), expected_status);
        issue
    }

    #[test]
    fn a_route_mapped_as_ptv2_passes_every_check() {
        let report = good().check();
        let checks: Vec<&str> = report.checks.iter().map(|c| c.check).collect();
        let expected: Vec<&str> = CHECKS.iter().map(|c| c.0).collect();
        assert_eq!(checks, expected);
        for check in &report.checks {
            assert_eq!(check.status, Status::Ok, "{}", check.check);
            let listed = CHECKS.iter().find(|c| c.0 == check.check).unwrap();
            assert_eq!(check.group, Some(listed.1));
            assert_eq!(check.category, Some(listed.2));
        }
        assert!(report.issues.is_empty());
    }

    #[test]
    fn a_disabled_check_is_skipped() {
        let mut options = CheckOptions::default();
        options.disabled.insert("version_tag".to_string());
        let route = good().without_tag("public_transport:version");
        let report = check(&route.relation(), &options);
        assert_eq!(status(&report, "version_tag"), skipped("disabled"));
        assert!(report.issues.is_empty());
    }

    #[test]
    fn required_tags() {
        let report = good().without_tag("route").check();
        let issue = fails(&report, "required_tags", Status::Error, &[]);
        assert_eq!(issue.data["key"], "route");
        assert_eq!(issue.group, Some("tags"));
        assert_eq!(issue.category, Some("ptv2"));
        assert_eq!(issue.bbox, None);

        let report = good().tag("type", "multipolygon").check();
        let issue = fails(&report, "required_tags", Status::Error, &[]);
        assert_eq!(issue.data["key"], "type");
    }

    #[test]
    fn recommended_tags() {
        let report = good().without_tag("from").check();
        let issue = fails(&report, "recommended_tags", Status::Warning, &[]);
        assert_eq!(issue.data["key"], "from");
        assert_eq!(issue.drift, None);

        // missing name is relaxed to info (consensus against synthetic names)
        let report = good().without_tag("name").check();
        let issue = fails(&report, "recommended_tags", Status::Info, &[]);
        assert_eq!(issue.data["key"], "name");
        assert_eq!(issue.drift, Some(Drift::Relaxed));
        let json = report.to_json();
        assert_eq!(
            json["issues"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["check"] == "recommended_tags")
                .unwrap()["drift"],
            json!("relaxed")
        );
        let report = good().without_tag("name").check_strict();
        let issue = fails(&report, "recommended_tags", Status::Warning, &[]);
        assert_eq!(issue.drift, Some(Drift::Relaxed));

        // ref, operator and network are only asked for without a route_master
        let route = good().without_tag("ref").without_tag("network");
        assert_eq!(status(&route.check(), "recommended_tags"), Status::Ok);
        let route = Fixture {
            in_route_master: false,
            ..route
        };
        let report = route.check();
        assert_eq!(status(&report, "recommended_tags"), Status::Warning);
        let keys: Vec<&str> = report
            .issues_of("recommended_tags")
            .map(|i| i.data["key"].as_str().unwrap())
            .collect();
        assert_eq!(keys, vec!["ref", "network"]);
    }

    #[test]
    fn route_master() {
        let route = Fixture {
            in_route_master: false,
            ..good()
        };
        let report = route.check();
        let issue = fails(&report, "route_master", Status::Warning, &[]);
        assert!(issue.data.is_empty());
    }

    #[test]
    fn version_tag() {
        let report = good().tag("public_transport:version", "1").check();
        let issue = fails(&report, "version_tag", Status::Warning, &[]);
        assert_eq!(issue.data["value"], "1");

        let report = good().without_tag("public_transport:version").check();
        let issue = fails(&report, "version_tag", Status::Warning, &[]);
        assert!(issue.data["value"].is_null());
    }

    #[test]
    fn schedule_tags() {
        let report = good()
            .without_tag("opening_hours")
            .without_tag("interval")
            .check();
        let issue = fails(&report, "schedule_tags", Status::Info, &[]);
        assert_eq!(issue.data["reason"], "missing");

        // any one of opening_hours, interval or interval:conditional satisfies presence
        let report = good().without_tag("opening_hours").check();
        assert_eq!(status(&report, "schedule_tags"), Status::Ok);
        let report = good()
            .without_tag("opening_hours")
            .without_tag("interval")
            .tag("interval:conditional", "00:15 @ (Mo-Fr 07:00-09:00)")
            .check();
        assert_eq!(status(&report, "schedule_tags"), Status::Ok);

        // duration alone is trip length, not a timetable
        let report = good()
            .without_tag("opening_hours")
            .without_tag("interval")
            .tag("duration", "00:45")
            .check();
        let issue = fails(&report, "schedule_tags", Status::Info, &[]);
        assert_eq!(issue.data["reason"], "missing");

        // valid OSM duration formats
        for val in ["5", "90", "0:15", "01:30", "00:12:30", "PT10M", "PT1H30M"] {
            let report = good().tag("interval", val).check();
            assert_eq!(status(&report, "schedule_tags"), Status::Ok, "{val}");
        }

        // invalid interval / duration / interval:conditional -> Warning
        for val in ["0", "every 10 min", "01:60", "1:5", "PT0M", "PT"] {
            let report = good().tag("interval", val).check();
            let issue = fails(&report, "schedule_tags", Status::Warning, &[]);
            assert_eq!(issue.data["reason"], "invalid_value");
            assert_eq!(issue.data["key"], "interval");
            assert_eq!(issue.data["value"], val);
        }

        let report = good().tag("duration", "fast").check();
        let issue = fails(&report, "schedule_tags", Status::Warning, &[]);
        assert_eq!(issue.data["key"], "duration");

        let report = good()
            .tag("interval:conditional", "10 @ (Mo-Fr); bad @ (Sa)")
            .check();
        let issue = fails(&report, "schedule_tags", Status::Warning, &[]);
        assert_eq!(issue.data["key"], "interval:conditional");
    }

    #[test]
    fn roundtrip() {
        let report = good().tag("roundtrip", "yes").check();
        let stops = [("node", 11), ("node", 13)];
        let issue = fails(&report, "roundtrip", Status::Info, &stops);
        assert_eq!(issue.data["value"], "yes");
        assert_eq!(issue.bbox, Some([0.0, 0.0, 0.002, 0.0]));

        // a loop: the last stop is the first one again
        let route = good().set(2, stop(11, 0.0, "A")).tag("to", "A");
        let report = route.check();
        let issue = fails(&report, "roundtrip", Status::Info, &[("node", 11); 2]);
        assert!(issue.data["value"].is_null());
        let report = route.tag("roundtrip", "yes").check();
        assert_eq!(status(&report, "roundtrip"), Status::Ok);

        // same first and last stop with entry_only / exit_only roles (as mapped on roundtrips)
        let entry = match platform(101, 0.0, "A") {
            M::Node(n) => M::Node(Node {
                role: "platform_entry_only".to_string(),
                ..n
            }),
            other => other,
        };
        let exit = match platform(101, 0.0, "A") {
            M::Node(n) => M::Node(Node {
                role: "platform_exit_only".to_string(),
                ..n
            }),
            other => other,
        };
        let plat_loop = good()
            .remove(2)
            .remove(0)
            .set(0, entry)
            .set(1, exit)
            .tag("to", "A");
        let report = plat_loop.check();
        fails(&report, "roundtrip", Status::Info, &[("node", 101); 2]);
        let report = plat_loop.tag("roundtrip", "yes").check();
        assert_eq!(status(&report, "roundtrip"), Status::Ok);

        // fewer than 2 stops
        let report = good().remove(3).remove(2).check();
        assert_eq!(status(&report, "roundtrip"), skipped("has_stops failed"));
    }

    #[test]
    fn from_to_names() {
        let report = good().tag("from", "X").check();
        let ends = [("node", 11), ("node", 101)];
        let issue = fails(&report, "from_to_names", Status::Info, &ends);
        assert_eq!(issue.data["key"], "from");
        assert_eq!(issue.data["value"], "X");
        assert_eq!(issue.data["stop_name"], "A");

        let report = good().tag("to", "X").check();
        let ends = [("node", 13), ("node", 103)];
        let issue = fails(&report, "from_to_names", Status::Info, &ends);
        assert_eq!(issue.data["key"], "to");
        assert_eq!(issue.data["stop_name"], "B");

        let report = good().without_tag("from").without_tag("to").check();
        let reason = skipped("recommended_tags failed");
        assert_eq!(status(&report, "from_to_names"), reason);

        let unnamed = |member: M, role: &str| with_role(with_tags(member, &[]), role);
        let route = good()
            .set(0, unnamed(stop(11, 0.0, ""), "stop"))
            .set(1, unnamed(platform(101, 0.0, ""), "platform"))
            .set(2, unnamed(stop(13, 0.002, ""), "stop"))
            .set(3, unnamed(platform(103, 0.002, ""), "platform"));
        let reason = skipped("the stops have no name");
        assert_eq!(status(&route.check(), "from_to_names"), reason);
    }

    #[test]
    fn member_roles() {
        for role in ["forward", "backward", "alternate", "stop_position"] {
            let report = good().set(4, with_role(way(1, &[11, 12]), role)).check();
            let issue = fails(&report, "member_roles", Status::Warning, &[("way", 1)]);
            assert_eq!(issue.data["role"], role);
            assert_eq!(issue.elements[0].role.as_deref(), Some(role));
            assert_eq!(issue.bbox, Some([0.0, 0.0, 0.001, 0.0]));
        }
        let hail_and_ride = with_role(way(1, &[11, 12]), "hail_and_ride");
        let report = good().set(4, hail_and_ride).check();
        assert_eq!(status(&report, "member_roles"), Status::Ok);
    }

    #[test]
    fn member_order() {
        // the last stop and its platform are listed after the first way
        let route = good().remove(3).remove(2);
        let route = route
            .push(stop(13, 0.002, "B"))
            .push(platform(103, 0.002, "B"));
        let report = route.check();
        let late = [("node", 13), ("node", 103)];
        let issue = fails(&report, "member_order", Status::Warning, &late);
        assert!(issue.data.is_empty());
    }

    #[test]
    fn member_types() {
        // a stop that is a way
        let report = good().push(with_role(way(3, &[13, 14]), "stop")).check();
        let issue = fails(&report, "member_types", Status::Error, &[("way", 3)]);
        assert_eq!(issue.data["role"], "stop");
        assert_eq!(issue.data["type"], "way");

        // a node that is not a stop or platform
        let report = good().set(0, with_role(stop(11, 0.0, "A"), "")).check();
        let issue = fails(&report, "member_types", Status::Error, &[("node", 11)]);
        assert_eq!(issue.data["role"], "");
        assert_eq!(issue.data["type"], "node");

        // a relation is only allowed as a platform
        let report = good().set(1, M::Relation(7, "platform")).check();
        assert_eq!(status(&report, "member_types"), Status::Ok);
        let report = good().push(M::Relation(7, "")).check();
        let issue = fails(&report, "member_types", Status::Error, &[("relation", 7)]);
        assert_eq!(issue.data["type"], "relation");
        assert_eq!(issue.bbox, None);

        // a platform can be a way
        let area = with_role(way(3, &[21, 22]), "platform");
        let area = with_tags(area, &[("public_transport", "platform"), ("name", "A")]);
        let report = good().set(1, area).check();
        assert_eq!(status(&report, "member_types"), Status::Ok);
    }

    #[test]
    fn has_ways() {
        let report = good().remove(5).remove(4).check();
        let issue = fails(&report, "has_ways", Status::Error, &[]);
        assert!(issue.data.is_empty());
        for check in [
            "stops_on_ways",
            "platforms_off_ways",
            "stops_near_route",
            "ways_connected",
            "ways_sorted",
            "oneway_direction",
            "route_ends_at_stops",
        ] {
            assert_eq!(
                status(&report, check),
                skipped("has_ways failed"),
                "{}",
                check
            );
        }
        assert_eq!(status(&report, "stops_order"), skipped("has_ways failed"));
    }

    #[test]
    fn has_stops() {
        let missing = |report: &Report| -> Vec<String> {
            let issues = report.issues_of("has_stops");
            issues
                .map(|i| i.data["missing"].as_str().unwrap().to_string())
                .collect()
        };
        // no platforms
        let report = good().remove(3).remove(1).check();
        let issue = fails(&report, "has_stops", Status::Warning, &[]);
        assert_eq!(issue.data["missing"], "platforms");
        // no stop positions
        let report = good().remove(2).remove(0).check();
        let issue = fails(&report, "has_stops", Status::Info, &[]);
        assert_eq!(issue.data["missing"], "stop_positions");
        assert_eq!(issue.drift, Some(Drift::Relaxed));
        let report = good().remove(2).remove(0).check_strict();
        fails(&report, "has_stops", Status::Warning, &[]);
        // one stop
        let report = good().remove(3).remove(2).check();
        assert_eq!(missing(&report), vec!["stops"]);
        // none
        let report = good().remove(3).remove(2).remove(1).remove(0).check();
        assert_eq!(status(&report, "has_stops"), Status::Warning);
        assert_eq!(
            missing(&report),
            vec!["stops", "stop_positions", "platforms"]
        );
        let reason = skipped("has_stops failed");
        assert_eq!(status(&report, "route_ends_at_stops"), reason);
    }

    #[test]
    fn stop_platform_pairs() {
        // stop 11 is followed by stop 13
        let report = good().remove(1).check();
        let issue = fails(
            &report,
            "stop_platform_pairs",
            Status::Warning,
            &[("node", 11)],
        );
        assert!(issue.data.is_empty());
        // the pair that is not there is not judged for its distance
        assert_eq!(status(&report, "stop_platform_pairs_near"), Status::Ok);

        // the last stop is the last member
        let route = good().remove(5).remove(4).remove(3);
        let report = route.check();
        fails(
            &report,
            "stop_platform_pairs",
            Status::Warning,
            &[("node", 13)],
        );
    }

    #[test]
    fn stop_platform_pairs_near() {
        // the platform of stop 11 is 111 m to the east
        let report = good().set(1, platform(101, 0.001, "A")).check();
        let pair = [("node", 11), ("node", 101)];
        let issue = fails(&report, "stop_platform_pairs_near", Status::Info, &pair);
        let distance = issue.data["distance_m"].as_f64().unwrap();
        assert!((distance - 111.8).abs() < 1.0, "{}", distance);

        let options = CheckOptions {
            stop_platform_pairs_near_max_distance_m: 200.0,
            ..CheckOptions::default()
        };
        let route = good().set(1, platform(101, 0.001, "A"));
        let report = check(&route.relation(), &options);
        assert_eq!(status(&report, "stop_platform_pairs_near"), Status::Ok);

        // a platform that is a way: the distance is to its nearest node
        let area = with_role(way(3, &[11, 40]), "platform");
        let area = with_tags(area, &[("public_transport", "platform"), ("name", "A")]);
        let report = good().set(1, area).check();
        assert_eq!(status(&report, "stop_platform_pairs_near"), Status::Ok);

        // a platform that is a relation is not judged
        let report = good().set(1, M::Relation(7, "platform")).check();
        assert_eq!(status(&report, "stop_platform_pairs_near"), Status::Ok);
    }

    #[test]
    fn stop_tags() {
        let untagged = with_role(with_tags(stop(11, 0.0, "A"), &[("name", "A")]), "stop");
        let report = good().set(0, untagged).check();
        let issue = fails(&report, "stop_tags", Status::Error, &[("node", 11)]);
        assert_eq!(issue.data["role"], "stop");
        assert!(issue.data["public_transport"].is_null());

        let legacy = [("highway", "bus_stop"), ("name", "A")];
        let legacy_stop = with_role(with_tags(stop(11, 0.0, "A"), &legacy), "stop");
        let report = good().set(0, legacy_stop).check();
        fails(&report, "stop_tags", Status::Warning, &[("node", 11)]);

        // a platform tagged as a stop position
        let wrong = with_role(stop(101, 0.0, "A"), "platform_entry_only");
        let report = good().set(1, wrong).check();
        let issue = fails(&report, "stop_tags", Status::Error, &[("node", 101)]);
        assert_eq!(issue.data["role"], "platform_entry_only");
        assert_eq!(issue.data["public_transport"], "stop_position");

        let legacy = [("railway", "platform"), ("name", "A")];
        let legacy_platform = with_role(with_tags(platform(101, 0.0, "A"), &legacy), "platform");
        let report = good().set(1, legacy_platform).check();
        fails(&report, "stop_tags", Status::Warning, &[("node", 101)]);
    }

    #[test]
    fn stop_mode() {
        let stop_tags = [("public_transport", "stop_position"), ("name", "A")];
        let no_mode = with_role(with_tags(stop(11, 0.0, "A"), &stop_tags), "stop");
        let report = good().set(0, no_mode).check();
        let issue = fails(&report, "stop_mode", Status::Warning, &[("node", 11)]);
        assert_eq!(issue.data["key"], "bus");

        // the stops are bus=yes, the route is a tram
        let report = good().tag("route", "tram").check();
        assert_eq!(status(&report, "stop_mode"), Status::Warning);
        assert_eq!(report.issues_of("stop_mode").count(), 2);
    }

    #[test]
    fn stops_on_ways() {
        // stop 14 is 111 m after the end of the last way
        let report = good().set(2, stop(14, 0.003, "B")).check();
        let issue = fails(&report, "stops_on_ways", Status::Error, &[("node", 14)]);
        assert!(issue.data.is_empty());
        assert_eq!(issue.bbox, Some([0.003, 0.0, 0.003, 0.0]));
    }

    #[test]
    fn platforms_off_ways() {
        // the platform is the node 12, between way 1 and way 2
        let on_way = with_role(stop(12, 0.001, "A"), "platform");
        let on_way = with_tags(on_way, &[("public_transport", "platform"), ("name", "A")]);
        let report = good().set(1, with_role(on_way, "platform")).check();
        let issue = fails(
            &report,
            "platforms_off_ways",
            Status::Warning,
            &[("node", 12)],
        );
        assert_eq!(issue.data["way"], 1);
    }

    #[test]
    fn ways_not_platforms() {
        let platform_tags = [("highway", "platform")];
        let report = good()
            .set(4, way_tagged(1, &[11, 12], &platform_tags))
            .check();
        let issue = fails(&report, "ways_not_platforms", Status::Error, &[("way", 1)]);
        assert_eq!(issue.data["key"], "highway");
        assert_eq!(issue.data["value"], "platform");
    }

    #[test]
    fn stops_order() {
        // the stops are listed last to first
        let route = good()
            .set(0, stop(13, 0.002, "B"))
            .set(1, platform(103, 0.002, "B"))
            .set(2, stop(11, 0.0, "A"))
            .set(3, platform(101, 0.0, "A"));
        let report = route.check();
        let issue = fails(&report, "stops_order", Status::Warning, &[("node", 11)]);
        assert!(issue.data.is_empty());

        // a way listed twice is travelled again: 11 -> 13 and back to 11
        let route = good()
            .set(2, stop(11, 0.0, "A"))
            .push(way(2, &[12, 13]))
            .push(way(1, &[11, 12]));
        assert_eq!(status(&route.check(), "stops_order"), Status::Ok);

        // skipped unless the ways are connected and sorted
        let report = good().set(5, way(2, &[22, 23])).check();
        let reason = skipped("ways_connected failed");
        assert_eq!(status(&report, "stops_order"), reason);
        let route = good().set(5, way(3, &[13, 14])).push(way(2, &[12, 13]));
        let reason = skipped("ways_sorted failed");
        assert_eq!(status(&route.check(), "stops_order"), reason);
    }

    #[test]
    fn route_ends_at_stops() {
        // the route goes on for two more ways after the last stop
        let route = good().push(way(3, &[13, 14])).push(way(6, &[14, 15]));
        let report = route.check();
        let last = [("node", 13), ("way", 6)];
        let issue = fails(&report, "route_ends_at_stops", Status::Warning, &last);
        assert_eq!(issue.data["end"], "last");

        // and starts one way before the first stop
        let mut route = good();
        route.members.insert(4, way(5, &[10, 11]));
        route.members.insert(4, way(4, &[9, 10]));
        let report = route.check();
        let first = [("node", 11), ("way", 4)];
        let issue = fails(&report, "route_ends_at_stops", Status::Warning, &first);
        assert_eq!(issue.data["end"], "first");

        // no stop members
        let report = good().remove(2).remove(0).check();
        let reason = skipped("has_stops failed");
        assert_eq!(status(&report, "route_ends_at_stops"), reason);
    }

    #[test]
    fn stops_near_route() {
        // the platform of stop 13 is 0.001 degrees (111 m) to the north of the street
        let far = M::Node(Node {
            tags: tags(&[("public_transport", "platform"), ("name", "B")]),
            role: "platform".to_string(),
            ..node(103, 0.001, 0.0015)
        });
        let route = good().set(3, far);
        let report = route.check();
        let issue = fails(&report, "stops_near_route", Status::Info, &[("node", 103)]);
        let distance = issue.data["distance_m"].as_f64().unwrap();
        assert!((distance - 111.2).abs() < 0.5, "{}", distance);

        let options = CheckOptions {
            stops_near_route_max_distance_m: 120.0,
            ..CheckOptions::default()
        };
        let report = check(&route.relation(), &options);
        assert_eq!(status(&report, "stops_near_route"), Status::Ok);
    }

    #[test]
    fn entry_exit_roles() {
        let exit_only = with_role(stop(11, 0.0, "A"), "stop_exit_only");
        let report = good().set(0, exit_only).check();
        let issue = fails(&report, "entry_exit_roles", Status::Info, &[("node", 11)]);
        assert_eq!(issue.data["role"], "stop_exit_only");

        let entry_only = with_role(platform(103, 0.002, "B"), "platform_entry_only");
        let report = good().set(3, entry_only).check();
        let issue = fails(&report, "entry_exit_roles", Status::Info, &[("node", 103)]);
        assert_eq!(issue.data["role"], "platform_entry_only");

        // the other way around is how a terminus is mapped
        let entry_only = with_role(stop(11, 0.0, "A"), "stop_entry_only");
        let report = good().set(0, entry_only).check();
        assert_eq!(status(&report, "entry_exit_roles"), Status::Ok);
    }

    #[test]
    fn ways_connected() {
        // way 3 starts 111 m after the end of way 2
        let report = good().push(way(3, &[14, 15])).check();
        let gap = [("way", 2), ("way", 3)];
        let issue = fails(&report, "ways_connected", Status::Error, &gap);
        let distance = issue.data["distance_m"].as_f64().unwrap();
        assert!((distance - 111.2).abs() < 0.5, "{}", distance);
        assert_eq!(issue.bbox, Some([0.001, 0.0, 0.004, 0.0]));
        // the pair is in different groups: left to ways_connected
        assert_eq!(status(&report, "ways_sorted"), Status::Ok);
    }

    #[test]
    fn ways_sorted() {
        // way 3 is listed before way 2
        let route = good().set(5, way(3, &[13, 14])).push(way(2, &[12, 13]));
        let report = route.check();
        let pair = [("way", 1), ("way", 3)];
        let issue = fails(&report, "ways_sorted", Status::Error, &pair);
        assert_eq!(issue.data["reason"], "not_adjacent");
        assert_eq!(status(&report, "ways_connected"), Status::Ok);

        // way 2 starts at the middle node of way 1
        let report = good().set(4, way(1, &[11, 12, 31])).check();
        let pair = [("way", 1), ("way", 2)];
        let issue = fails(&report, "ways_sorted", Status::Error, &pair);
        assert_eq!(issue.data["reason"], "not_at_way_end");

        // any node of a closed way (a roundabout) counts
        let roundabout = way(5, &[13, 41, 42, 43, 13]);
        let route = good().push(roundabout).push(way(6, &[42, 50]));
        assert_eq!(status(&route.check(), "ways_sorted"), Status::Ok);
    }

    #[test]
    fn oneway_direction() {
        let against = [("highway", "residential"), ("oneway", "-1")];
        let route = good().set(5, way_tagged(2, &[12, 13], &against));
        let report = route.check();
        let issue = fails(&report, "oneway_direction", Status::Info, &[("way", 2)]);
        assert_eq!(issue.data["oneway"], "-1");

        let along = [("highway", "residential"), ("oneway", "yes")];
        let report = good().set(5, way_tagged(2, &[12, 13], &along)).check();
        assert_eq!(status(&report, "oneway_direction"), Status::Ok);

        // a contraflow bus lane
        let contraflow = [("oneway", "-1"), ("busway", "opposite_lane")];
        let report = good().set(5, way_tagged(2, &[12, 13], &contraflow)).check();
        assert_eq!(status(&report, "oneway_direction"), Status::Ok);

        // never for rail routes
        let report = route.tag("route", "tram").check();
        assert_eq!(status(&report, "oneway_direction"), Status::Ok);

        // a way without a connecting neighbour is not judged
        let route = good().set(4, way_tagged(1, &[21, 22], &against));
        assert_eq!(status(&route.check(), "oneway_direction"), Status::Ok);
    }

    #[test]
    fn way_types() {
        let report = good().set(4, way_tagged(1, &[11, 12], &[])).check();
        let issue = fails(&report, "way_types", Status::Info, &[("way", 1)]);
        assert_eq!(issue.data["key"], "highway");
        assert!(issue.data["value"].is_null());

        let proposed = [("highway", "proposed")];
        let report = good().set(4, way_tagged(1, &[11, 12], &proposed)).check();
        let issue = fails(&report, "way_types", Status::Info, &[("way", 1)]);
        assert_eq!(issue.data["value"], "proposed");

        // streets on a tram route
        let report = good().tag("route", "tram").check();
        assert_eq!(report.issues_of("way_types").count(), 2);
        assert_eq!(issue_keys(&report, "way_types"), vec!["railway"; 2]);

        let ferry = [("route", "ferry")];
        let route = good()
            .tag("route", "ferry")
            .set(4, way_tagged(1, &[11, 12], &ferry));
        let report = route.check();
        let issue = fails(&report, "way_types", Status::Info, &[("way", 2)]);
        assert_eq!(issue.data["key"], "route");
    }

    fn issue_keys(report: &Report, id: &str) -> Vec<String> {
        let issues = report.issues_of(id);
        issues
            .map(|i| i.data["key"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn way_access() {
        let private = [("highway", "service"), ("motor_vehicle", "private")];
        let route = good().set(4, way_tagged(1, &[11, 12], &private));
        let report = route.check();
        let issue = fails(&report, "way_access", Status::Info, &[("way", 1)]);
        assert_eq!(issue.data["key"], "motor_vehicle");
        assert_eq!(issue.data["value"], "private");

        let bus_gate = [("highway", "service"), ("access", "no"), ("psv", "yes")];
        let report = good().set(4, way_tagged(1, &[11, 12], &bus_gate)).check();
        assert_eq!(status(&report, "way_access"), Status::Ok);

        // only on bus and trolleybus routes
        let report = route.tag("route", "tram").check();
        assert_eq!(status(&report, "way_access"), Status::Ok);
    }

    #[test]
    fn route_multiple_masters() {
        let mut route = good();
        assert_eq!(status(&route.check(), "route_multiple_masters"), Status::Ok);
        let mut second = route.route_masters[0].clone();
        second.id = 3;
        route.route_masters.push(second);
        let report = route.check();
        let issue = fails(&report, "route_multiple_masters", Status::Warning, &[]);
        assert_eq!(issue.category, Some("custom"));
        assert_eq!(issue.data["route_masters"], json!([2, 3]));
    }

    #[test]
    fn route_master_tags() {
        let mut route = good().tag("network", "Other");
        let report = route.check();
        let issue = fails(&report, "route_master_tags", Status::Warning, &[]);
        assert_eq!(issue.data["key"], "network");
        assert_eq!(issue.data["route_master"], 2);
        assert_eq!(issue.data["route_master_value"], "Network");

        // a tag that only one of the two has is not a difference
        let report = good().tag("colour", "red").check();
        assert_eq!(status(&report, "route_master_tags"), Status::Ok);

        route.route_masters.clear();
        let report = route.check();
        let reason = skipped("route_master failed");
        assert_eq!(status(&report, "route_master_tags"), reason);
    }

    #[test]
    fn name_format() {
        let reason = |route: Fixture| {
            let report = route.check();
            let check = report.check("name_format").unwrap();
            assert_eq!(check.drift, Some(Drift::Contradicted));
            let issue = fails(&report, "name_format", Status::Info, &[]);
            assert_eq!(issue.drift, Some(Drift::Contradicted));
            let json = report.to_json();
            assert_eq!(
                json["issues"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|i| i["check"] == "name_format")
                    .unwrap()["drift"],
                json!("contradicted")
            );
            issue.data["reason"].as_str().unwrap().to_string()
        };
        // a name that is not in the form of the proposal is only an issue with strict_2011
        for name in ["Bus 1", "Bus 1: A <=> B"] {
            let route = good().tag("name", name);
            assert_eq!(status(&route.check(), "name_format"), Status::Ok, "{name}");
            let report = route.check_strict();
            let issue = fails(&report, "name_format", Status::Warning, &[]);
            assert_eq!(issue.data["reason"], "form", "{name}");
        }
        assert_eq!(reason(good().tag("name", "Bus 2: A => B")), "ref");
        assert_eq!(reason(good().tag("name", "Bus 1: C => B")), "from");
        assert_eq!(reason(good().tag("name", "Bus 1: A => C")), "to");

        // via is not checked against name
        for (name, via) in [
            ("Bus 1: A => B", Some("C")),
            ("Bus 1: A => C => B", None),
            ("Bus 1: A => C => D => B", Some("C;E")),
            ("Bus 1: A → C → D → B", Some("C;D")),
            ("Bus 1: Town A (north) -> B", None),
        ] {
            let mut route = good().tag("name", name);
            if let Some(via) = via {
                route = route.tag("via", via);
            }
            assert_eq!(status(&route.check(), "name_format"), Status::Ok, "{name}");
        }

        let report = good().without_tag("name").check();
        let reason = skipped("recommended_tags failed");
        assert_eq!(status(&report, "name_format"), reason);
    }

    #[test]
    fn platform_mode() {
        let untagged = with_tags(platform(101, 0.0, "A"), &[("public_transport", "platform")]);
        let report = good().set(1, untagged).check();
        let issue = fails(&report, "platform_mode", Status::Info, &[("node", 101)]);
        assert_eq!(issue.data["key"], "bus");

        // only asked of the modes that have their own key on a platform
        let untagged = with_tags(platform(101, 0.0, "A"), &[("public_transport", "platform")]);
        let report = good().tag("route", "train").set(1, untagged).check();
        assert_eq!(status(&report, "platform_mode"), Status::Ok);

        // highway=bus_stop already implies bus=yes on a bus route
        let bus_stop = with_tags(
            platform(101, 0.0, "A"),
            &[("public_transport", "platform"), ("highway", "bus_stop")],
        );
        let report = good().set(1, bus_stop).check();
        assert_eq!(status(&report, "platform_mode"), Status::Ok);
    }

    #[test]
    fn ways_end_at_stops() {
        // way 1 starts one node before the first stop
        let route = good().set(4, way(1, &[10, 11, 12]));
        let report = route.check();
        let expected = [("node", 11), ("way", 1)];
        let issue = fails(&report, "ways_end_at_stops", Status::Info, &expected);
        assert_eq!(issue.data["end"], "first");
        assert_eq!(status(&report, "route_ends_at_stops"), Status::Ok);

        // a stop that is not on the way is left to route_ends_at_stops
        let report = good().set(4, way(1, &[10, 12])).check();
        assert_eq!(status(&report, "ways_end_at_stops"), Status::Ok);

        // a route that ends on a roundabout
        let report = good().set(5, way(2, &[12, 13, 14, 12])).check();
        assert_eq!(status(&report, "ways_end_at_stops"), Status::Ok);

        let report = good().remove(5).remove(4).check();
        let reason = skipped(HAS_WAYS_FAILED);
        assert_eq!(status(&report, "ways_end_at_stops"), reason);
    }

    #[test]
    fn ways_end_near_platforms() {
        // the first platform is 111 m after the start of the first way
        let route = good().set(1, platform(101, 0.001, "A"));
        let report = route.check();
        let expected = [("node", 101), ("way", 1)];
        let issue = fails(&report, "ways_end_near_platforms", Status::Info, &expected);
        assert_eq!(issue.data["end"], "first");
        assert_eq!(issue.data["distance_m"], 111.7);

        let options = CheckOptions {
            ways_end_near_platforms_max_distance_m: 200.0,
            ..CheckOptions::default()
        };
        let report = check(&route.relation(), &options);
        assert_eq!(status(&report, "ways_end_near_platforms"), Status::Ok);

        let report = good().remove(3).check();
        let reason = skipped(HAS_STOPS_FAILED);
        assert_eq!(status(&report, "ways_end_near_platforms"), reason);
    }

    #[test]
    fn platforms_order() {
        let route = good()
            .set(1, platform(101, 0.002, "B"))
            .set(3, platform(103, 0.0, "A"));
        let report = route.check();
        fails(
            &report,
            "platforms_order",
            Status::Warning,
            &[("node", 103)],
        );

        // a platform far from the route is left to stops_near_route
        let far = M::Node(Node {
            lat: 0.01,
            ..node(103, 0.0, 0.0)
        });
        let report = good().set(3, with_role(far, "platform")).check();
        assert_eq!(status(&report, "platforms_order"), Status::Ok);

        // the route comes back along the same street: both orders are met
        let back = good()
            .set(1, platform(101, 0.002, "B"))
            .set(3, platform(103, 0.0, "A"))
            .push(way(3, &[13, 14]))
            .push(way(4, &[14, 13]))
            .push(way(5, &[13, 12]))
            .push(way(6, &[12, 11]));
        assert_eq!(status(&back.check(), "platforms_order"), Status::Ok);
    }

    #[test]
    fn platforms_side() {
        // the route goes east: a platform to the north is on its left
        let route = good()
            .set(3, platform(102, 0.001, "C"))
            .push(platform(103, 0.002, "B"));
        let route = Fixture {
            members: {
                let mut members = route.members.clone();
                let last = members.pop().unwrap();
                members.insert(4, last);
                members
            },
            ..route
        };
        let report = route.check();
        let issue = fails(&report, "platforms_side", Status::Info, &[("node", 102)]);
        assert_eq!(issue.data["side"], "left");

        let options = CheckOptions {
            platforms_side_driving_side: DrivingSide::Left,
            ..CheckOptions::default()
        };
        let report = check(&route.relation(), &options);
        assert_eq!(status(&report, "platforms_side"), Status::Ok);

        let report = route.tag("route", "tram").check();
        assert_eq!(status(&report, "platforms_side"), Status::Ok);
    }

    #[test]
    fn platforms_side_of_a_street_driven_out_and_back() {
        // the route turns back 22 m after the platform: it is on its left on the way out
        // and on its right on the way back
        let mut route = good()
            .set(3, platform(102, 0.0018, "C"))
            .push(way(3, &[13, 12]));
        route.members.insert(4, platform(103, 0.001, "B"));
        assert_eq!(status(&route.check(), "platforms_side"), Status::Ok);

        // the same street only driven out
        let route = route.remove(7);
        fails(
            &route.check(),
            "platforms_side",
            Status::Info,
            &[("node", 102)],
        );
    }

    #[test]
    fn way_suitable() {
        let data = |way_tags: &[(&str, &str)]| {
            let report = good().set(4, way_tagged(1, &[11, 12], way_tags)).check();
            let issue = fails(&report, "way_suitable", Status::Info, &[("way", 1)]);
            issue.data.clone()
        };
        assert_eq!(data(&[("highway", "footway")])["reason"], "highway");
        let service = data(&[("highway", "service"), ("service", "driveway")]);
        assert_eq!(service["reason"], "service");
        let access = data(&[("highway", "residential"), ("access", "bus")]);
        assert_eq!(access["reason"], "access_value");
        assert_eq!(access["key"], "access");

        let ok = [("highway", "pedestrian"), ("bus", "yes")];
        let report = good().set(4, way_tagged(1, &[11, 12], &ok)).check();
        assert_eq!(status(&report, "way_suitable"), Status::Ok);
    }

    #[test]
    fn way_barriers() {
        let with_node = |node_tags: &[(&str, &str)]| {
            let M::Way(mut way) = way(1, &[11, 12]) else {
                unreachable!()
            };
            way.nodes[1].tags = tags(node_tags);
            good().set(4, M::Way(way)).check()
        };
        let report = with_node(&[("barrier", "bollard")]);
        let issue = fails(&report, "way_barriers", Status::Info, &[("way", 1)]);
        assert_eq!(issue.data["node"], 12);
        assert_eq!(issue.data["key"], "barrier");

        let report = with_node(&[("barrier", "gate"), ("access", "no")]);
        assert_eq!(issue_key(&report), "access");

        for open in [
            vec![("barrier", "bollard"), ("bus", "yes")],
            vec![("barrier", "gate"), ("access", "no"), ("psv", "yes")],
            vec![("barrier", "toll_booth")],
        ] {
            assert_eq!(status(&with_node(&open), "way_barriers"), Status::Ok);
        }
    }

    fn issue_key(report: &Report) -> String {
        let issue = issue(report, "way_barriers");
        issue.data["key"].as_str().unwrap().to_string()
    }
}
