//! The PTv2 checker: is a route relation mapped as the Public Transport proposal asks.
//! It reads the relation as mapped, in member order, and never looks at the converter.

use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{json, Map, Value};

use super::converter::meters;
use super::options::CheckOptions;
use super::relation::{
    dist_haversine, is_itinerary_role, Member, Node, Relation, Way, RAIL_ROUTES,
};
use super::report::{bbox, Check, Element, Issue, OsmType, Report, Severity};

/// ids of the checks and their group, in the order they are reported
pub const CHECKS: [(&str, &str); 27] = [
    ("required_tags", "tags"),
    ("recommended_tags", "tags"),
    ("route_master", "tags"),
    ("version_tag", "tags"),
    ("roundtrip", "tags"),
    ("from_to_names", "tags"),
    ("member_roles", "members"),
    ("member_order", "members"),
    ("member_types", "members"),
    ("has_ways", "members"),
    ("has_stops", "members"),
    ("stop_platform_pairs", "members"),
    ("stop_platform_pairs_near", "members"),
    ("stop_tags", "stops"),
    ("stop_mode", "stops"),
    ("stops_on_ways", "stops"),
    ("platforms_off_ways", "stops"),
    ("ways_not_platforms", "stops"),
    ("stops_order", "stops"),
    ("route_ends_at_stops", "stops"),
    ("stops_near_route", "stops"),
    ("entry_exit_roles", "stops"),
    ("ways_connected", "ways"),
    ("ways_sorted", "ways"),
    ("oneway_direction", "ways"),
    ("way_types", "ways"),
    ("way_access", "ways"),
];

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

/// meters from the node `p` to the segment between the nodes `a` and `b`
fn segment_distance(p: &Node, a: &Node, b: &Node) -> f64 {
    let radius = 6_371_000_f64;
    let scale = p.lat.to_radians().cos();
    let local = |n: &Node| {
        (
            radius * (n.lon - p.lon).to_radians() * scale,
            radius * (n.lat - p.lat).to_radians(),
        )
    };
    let ((ax, ay), (bx, by)) = (local(a), local(b));
    let (dx, dy) = (bx - ax, by - ay);
    let length_sq = dx * dx + dy * dy;
    let t = if length_sq > 0.0 {
        (-(ax * dx + ay * dy) / length_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (ax + t * dx).hypot(ay + t * dy)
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
                self.issue(
                    "recommended_tags",
                    Severity::Warning,
                    format!("{key} is not set"),
                    &[],
                    json!({ "key": key }),
                )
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
            Severity::Info,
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
        let value = tag(&self.relation.tags, "roundtrip");
        let message = match (first == last, value == Some("yes")) {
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

    // members

    fn member_roles(&self) -> Vec<Issue> {
        let members = self.relation.members.iter();
        members
            .filter(|m| !ROLES.contains(&m.role.as_str()))
            .map(|m| {
                self.issue(
                    "member_roles",
                    Severity::Error,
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
            Severity::Error,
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
                "stops",
                "the route has fewer than 2 stops",
            ),
            (
                self.stops.is_empty(),
                "stop_positions",
                "the route has no stop positions",
            ),
            (
                self.platforms.is_empty(),
                "platforms",
                "the route has no platforms",
            ),
        ];
        rules
            .iter()
            .filter(|(broken, _, _)| *broken)
            .map(|(_, missing, message)| {
                self.issue(
                    "has_stops",
                    Severity::Warning,
                    message.to_string(),
                    &[],
                    json!({ "missing": missing }),
                )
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
                    Severity::Error,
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
        let mut nearest = f64::INFINITY;
        for way in &self.ways {
            if way.nodes.len() == 1 {
                nearest = nearest.min(dist_haversine(node, &way.nodes[0]));
            }
            for step in way.nodes.windows(2) {
                nearest = nearest.min(segment_distance(node, &step[0], &step[1]));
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
    for (id, group) in CHECKS {
        let check = Check::new(id, Some(group), None);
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
    use crate::parser::relation::Tags;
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
            tags: tags(&[("public_transport", "platform"), ("name", name)]),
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
            let group = CHECKS.iter().find(|c| c.0 == check.check).unwrap().1;
            assert_eq!(check.group, Some(group));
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
        let issue = fails(&report, "version_tag", Status::Info, &[]);
        assert_eq!(issue.data["value"], "1");

        let report = good().without_tag("public_transport:version").check();
        let issue = fails(&report, "version_tag", Status::Info, &[]);
        assert!(issue.data["value"].is_null());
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
            let issue = fails(&report, "member_roles", Status::Error, &[("way", 1)]);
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
        let issue = fails(&report, "member_order", Status::Error, &late);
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
        assert_eq!(missing(&report), vec!["stop_positions"]);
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
            Status::Error,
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
}
