//! The checks of what is linked to the routes. Route masters, stop areas and stations are
//! in the PTv2 proposal: their checks are `ptv2`, as severe as the proposal words the rule
//! (mandatory: error, recommended: warning, optional: info). Stop area groups are not in
//! it: every one of their checks is `custom` and `info`.

use rustc_hash::FxHashMap;
use serde_json::{json, Map, Value};

use super::relation::{
    Member, RouteMaster, Station, StationGeometry, StopArea, StopAreaGroup, Tags,
};
use super::report::{Check, Drift, Element, Issue, OsmType, Report, Severity};

/// ids of the checks, their group and their category, in the order they are reported
type Checks = [(&'static str, &'static str, &'static str)];

pub const ROUTE_MASTER_CHECKS: [(&str, &str, &str); 6] = [
    ("required_tags", "tags", "ptv2"),
    ("recommended_tags", "tags", "ptv2"),
    ("member_types", "members", "ptv2"),
    ("member_relations", "members", "ptv2"),
    ("member_roles", "members", "ptv2"),
    ("has_routes", "members", "ptv2"),
];

pub const STOP_AREA_CHECKS: [(&str, &str, &str); 7] = [
    ("required_tags", "tags", "ptv2"),
    ("recommended_tags", "tags", "ptv2"),
    ("member_roles", "members", "ptv2"),
    ("has_stop_position", "members", "ptv2"),
    ("has_platform", "members", "ptv2"),
    ("trivial_stop_area", "members", "ptv2"),
    ("routes_consistent", "members", "custom"),
];

pub const STATION_CHECKS: [(&str, &str, &str); 4] = [
    ("area_or_building", "tags", "ptv2"),
    ("recommended_tags", "tags", "ptv2"),
    ("optional_tags", "tags", "ptv2"),
    ("closed_outline", "geometry", "ptv2"),
];

pub const STOP_AREA_GROUP_CHECKS: [(&str, &str, &str); 4] = [
    ("required_tags", "tags", "custom"),
    ("recommended_tags", "tags", "custom"),
    ("member_types", "members", "custom"),
    ("has_stop_areas", "members", "custom"),
];

/// tags the proposal maps to `public_transport=platform`
const LEGACY_PLATFORM_TAGS: [(&str, &str); 3] = [
    ("highway", "bus_stop"),
    ("highway", "platform"),
    ("railway", "platform"),
];

fn tag<'a>(tags: &'a Tags, key: &str) -> Option<&'a str> {
    tags.get(key).map(String::as_str)
}

/// A finding of the check `check` of `checks`, about `members` or about the object itself
fn issue(
    checks: &'static Checks,
    check: &'static str,
    severity: Severity,
    message: String,
    members: &[&Member],
    data: Value,
) -> Issue {
    let listed = checks.iter().find(|c| c.0 == check);
    Issue {
        check,
        group: listed.map(|c| c.1),
        category: listed.map(|c| c.2),
        drift: None,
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
        bbox: None,
        data: data.as_object().cloned().unwrap_or_else(Map::new),
    }
}

/// every check of `checks` with what `run` finds for it
fn report(checks: &'static Checks, run: impl Fn(&'static str) -> Vec<Issue>) -> Report {
    let mut report = Report::default();
    for (id, group, category) in checks {
        let check = Check::new(id, Some(group), Some(category), None);
        report.add(check, run(id));
    }
    report
}

/// one issue of `check` for each of `keys` that is not set
fn missing_tags(
    checks: &'static Checks,
    check: &'static str,
    severity: Severity,
    tags: &Tags,
    keys: &[&str],
) -> Vec<Issue> {
    let missing = keys.iter().filter(|key| !tags.contains_key(**key));
    missing
        .map(|key| {
            let message = format!("{key} is not set");
            issue(checks, check, severity, message, &[], json!({ "key": key }))
        })
        .collect()
}

/// The `ref` of a stop area or, unless `strict_2011`, any `ref:*`
fn stop_area_ref(tags: &Tags, strict_2011: bool) -> Option<&str> {
    tag(tags, "ref").or_else(|| {
        let mut namespaced = tags.keys().filter(|key| key.starts_with("ref:"));
        namespaced
            .find_map(|key| tag(tags, key))
            .filter(|_| !strict_2011)
    })
}

/// Is a `type=route_master` relation mapped as the PTv2 proposal asks. `route_modes` has
/// `route=*` of the `type=route` relations of the file, and `None` for its other relations
pub fn route_master(master: &RouteMaster, route_modes: &FxHashMap<u64, Option<String>>) -> Report {
    let checks = &ROUTE_MASTER_CHECKS;
    let mode = tag(&master.tags, "route_master");
    let members = &master.members;
    let relations = || members.iter().filter(|m| m.osm_type == OsmType::Relation);
    report(checks, |check| match check {
        "required_tags" => missing_tags(
            checks,
            check,
            Severity::Error,
            &master.tags,
            &["route_master"],
        ),
        "recommended_tags" => missing_tags(
            checks,
            check,
            Severity::Warning,
            &master.tags,
            &["ref", "name", "operator", "network"],
        ),
        "member_types" => members
            .iter()
            .filter(|m| m.osm_type != OsmType::Relation)
            .map(|m| {
                let message = format!(
                    "{} {} is a member of the route_master: only route relations are",
                    m.osm_type.as_str(),
                    m.id
                );
                issue(checks, check, Severity::Error, message, &[m], json!({}))
            })
            .collect(),
        "member_relations" => relations()
            .filter_map(|m| {
                let Some(route) = route_modes.get(&m.id)? else {
                    let message = format!("relation {} is not a type=route relation", m.id);
                    let data = json!({ "route": null, "route_master": mode });
                    return Some(issue(checks, check, Severity::Error, message, &[m], data));
                };
                let mode = mode.filter(|mode| mode != route)?;
                let message = format!(
                    "relation {} has route={route} but the route_master has route_master={mode}",
                    m.id
                );
                let data = json!({ "route": route, "route_master": mode });
                Some(issue(checks, check, Severity::Error, message, &[m], data))
            })
            .collect(),
        "member_roles" => members
            .iter()
            .filter(|m| !m.role.is_empty())
            .map(|m| {
                let message = format!(
                    "{} {} has the role \"{}\": the members of a route_master have none",
                    m.osm_type.as_str(),
                    m.id,
                    m.role
                );
                issue(checks, check, Severity::Error, message, &[m], json!({}))
            })
            .collect(),
        "has_routes" if relations().next().is_none() => vec![issue(
            checks,
            check,
            Severity::Error,
            "the route_master has no route relations".to_string(),
            &[],
            json!({}),
        )],
        _ => Vec::new(),
    })
}

/// A member of a stop area and what the file has of it
pub struct StopAreaMember<'a> {
    pub member: &'a Member,
    /// its tags, when the file has it
    pub tags: Option<&'a Tags>,
    /// ids of the routes loaded it is a stop or platform of
    pub routes: &'a [u64],
}

impl StopAreaMember<'_> {
    fn is(&self, value: &str) -> bool {
        self.tags
            .is_some_and(|tags| tag(tags, "public_transport") == Some(value))
    }

    fn is_stop(&self) -> bool {
        self.member.role == "stop" || self.is("stop_position")
    }

    fn is_platform(&self) -> bool {
        let legacy = |tags: &Tags| {
            LEGACY_PLATFORM_TAGS
                .iter()
                .any(|(k, v)| tag(tags, k) == Some(*v))
        };
        self.member.role == "platform"
            || self.is("platform")
            || (!self.is_stop() && self.tags.is_some_and(legacy))
    }
}

/// Is a `public_transport=stop_area` relation mapped as the PTv2 proposal asks.
/// `members` are the members of `area`, in member order. The proposal recommends both `name`
/// and `ref`; only with `strict_2011` is each one asked for: one of them identifies the stop
pub fn stop_area(area: &StopArea, members: &[StopAreaMember], strict_2011: bool) -> Report {
    let checks = &STOP_AREA_CHECKS;
    let one = |check, severity, message: &str, data| {
        vec![issue(
            checks,
            check,
            severity,
            message.to_string(),
            &[],
            data,
        )]
    };
    report(checks, |check| match check {
        "required_tags" if tag(&area.tags, "type") != Some("public_transport") => one(
            check,
            Severity::Error,
            "type=public_transport is not set",
            json!({ "key": "type" }),
        ),
        // something has to identify the stop area to people: its name, or at least its ref.
        // Many networks number their stops in a `ref:*` (like `ref:IFOPT`) instead of `ref`
        "recommended_tags" => match (
            tag(&area.tags, "name"),
            stop_area_ref(&area.tags, strict_2011),
        ) {
            (None, None) if !strict_2011 => one(
                check,
                Severity::Warning,
                "neither name nor ref is set",
                json!({ "key": "name" }),
            ),
            (name, number) => {
                let severity = if strict_2011 {
                    Severity::Warning
                } else {
                    Severity::Info
                };
                let keys: &[&str] = if number.is_some() {
                    &["name"]
                } else {
                    &["name", "ref"]
                };
                let mut issues = missing_tags(checks, check, severity, &area.tags, keys);
                if name.or(number).is_some() {
                    for issue in &mut issues {
                        issue.drift = Some(Drift::Relaxed);
                    }
                }
                issues
            }
        },
        "member_roles" => members.iter().filter_map(stop_area_role).collect(),
        "has_stop_position" if !members.iter().any(StopAreaMember::is_stop) => one(
            check,
            Severity::Warning,
            "the stop area has no stop position",
            json!({}),
        ),
        "has_platform" if !members.iter().any(StopAreaMember::is_platform) => one(
            check,
            Severity::Warning,
            "the stop area has no platform",
            json!({}),
        ),
        "trivial_stop_area" => match members {
            [only] if only.member.osm_type == OsmType::Node => vec![issue(
                checks,
                check,
                Severity::Warning,
                "the stop area has only one node: its tags can be on the node".to_string(),
                &[only.member],
                json!({}),
            )],
            _ => Vec::new(),
        },
        "routes_consistent" => routes_consistent(members).into_iter().collect(),
        _ => Vec::new(),
    })
}

/// the role of a member is not the one the proposal gives to what the member is
fn stop_area_role(member: &StopAreaMember) -> Option<Issue> {
    let role = member.member.role.as_str();
    let (osm_type, id) = (member.member.osm_type.as_str(), member.member.id);
    let (expected, message) = if !matches!(role, "" | "stop" | "platform" | "entrance") {
        let message =
            format!("{osm_type} {id} has the role \"{role}\": it is not a role of a stop area");
        (None, message)
    } else if role == "stop" && member.member.osm_type != OsmType::Node {
        (
            None,
            format!("{osm_type} {id} has the role stop but is not a node"),
        )
    } else if member.is("stop_position") && role != "stop" {
        let message = format!("{osm_type} {id} is a stop position but its role is \"{role}\"");
        (Some("stop"), message)
    } else if member.is("platform") && role != "platform" {
        let message = format!("{osm_type} {id} is a platform but its role is \"{role}\"");
        (Some("platform"), message)
    } else if member.is("station") && !role.is_empty() {
        let message = format!("{osm_type} {id} is a station but its role is \"{role}\"");
        (Some(""), message)
    } else {
        return None;
    };
    Some(issue(
        &STOP_AREA_CHECKS,
        "member_roles",
        Severity::Warning,
        message,
        &[member.member],
        json!({ "expected": expected }),
    ))
}

/// the stop positions and the platforms of a stop area are of the same routes
fn routes_consistent(members: &[StopAreaMember]) -> Option<Issue> {
    let routes_of = |stops: bool| {
        let wanted = |m: &&StopAreaMember| if stops { m.is_stop() } else { m.is_platform() };
        let members = members.iter().filter(wanted);
        let mut routes: Vec<u64> = members.flat_map(|m| m.routes).copied().collect();
        routes.sort_unstable();
        routes.dedup();
        routes
    };
    let stops = routes_of(true);
    let platforms = routes_of(false);
    if stops.is_empty() || platforms.is_empty() || stops == platforms {
        return None;
    }
    let only = |a: &[u64], b: &[u64]| -> Vec<u64> {
        a.iter().filter(|id| !b.contains(id)).copied().collect()
    };
    Some(issue(
        &STOP_AREA_CHECKS,
        "routes_consistent",
        Severity::Warning,
        "the stop positions and the platforms of the stop area are not of the same routes"
            .to_string(),
        &[],
        json!({
            "only_stop_positions": only(&stops, &platforms),
            "only_platforms": only(&platforms, &stops),
        }),
    ))
}

/// Is a `public_transport=station` mapped as the PTv2 proposal asks. `area_or_building` only
/// runs with `strict_2011`: a closed station way is an area without `area=yes`
pub fn station(station: &Station, strict_2011: bool) -> Report {
    let checks = &STATION_CHECKS;
    let tags = &station.tags;
    let set = |key: &str| tag(tags, key).is_some_and(|value| value != "no");
    let run = |check| match check {
        "area_or_building"
            if station.osm_type == OsmType::Way && !set("area") && !set("building") =>
        {
            let mut issue = issue(
                checks,
                check,
                Severity::Error,
                "the station is a way without area=yes or building=*".to_string(),
                &[],
                json!({}),
            );
            issue.drift = Some(Drift::Contradicted);
            vec![issue]
        }
        "recommended_tags" => missing_tags(checks, check, Severity::Warning, tags, &["name"]),
        "optional_tags" => missing_tags(
            checks,
            check,
            Severity::Info,
            tags,
            &["operator", "network"],
        ),
        "closed_outline" if station.geometry == StationGeometry::None => vec![issue(
            checks,
            check,
            Severity::Error,
            "the outline of the station is not closed".to_string(),
            &[],
            json!({}),
        )],
        _ => Vec::new(),
    };
    let mut report = Report::default();
    for (id, group, category) in checks {
        let mut check = Check::new(id, Some(group), Some(category), None);
        if *id == "area_or_building" {
            check.drift = Some(Drift::Contradicted);
            if !strict_2011 {
                report.skip(check, "contradicted");
                continue;
            }
        }
        report.add(check, run(id));
    }
    report
}

/// What is known of a `public_transport=stop_area_group` relation. It is not in the PTv2
/// proposal: nothing here is more than `info`
pub fn stop_area_group(group: &StopAreaGroup) -> Report {
    let checks = &STOP_AREA_GROUP_CHECKS;
    let info = |check, message: String, members: &[&Member], data| {
        issue(checks, check, Severity::Info, message, members, data)
    };
    let relations = || {
        group
            .members
            .iter()
            .filter(|m| m.osm_type == OsmType::Relation)
    };
    report(checks, |check| match check {
        "required_tags" if tag(&group.tags, "type") != Some("public_transport") => vec![info(
            check,
            "type=public_transport is not set".to_string(),
            &[],
            json!({ "key": "type" }),
        )],
        "recommended_tags" => missing_tags(checks, check, Severity::Info, &group.tags, &["name"]),
        "member_types" => group
            .members
            .iter()
            .filter(|m| m.osm_type != OsmType::Relation || !m.role.is_empty())
            .map(|m| {
                let message = format!(
                    "{} {} with the role \"{}\" is a member of the stop area group: \
                     stop area relations without a role are",
                    m.osm_type.as_str(),
                    m.id,
                    m.role
                );
                info(check, message, &[m], json!({}))
            })
            .collect(),
        "has_stop_areas" if relations().count() < 2 => vec![info(
            check,
            "the stop area group has less than two stop areas".to_string(),
            &[],
            json!({ "count": relations().count() }),
        )],
        _ => Vec::new(),
    })
}
