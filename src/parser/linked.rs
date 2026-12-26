//! What is linked to the routes: their `type=route_master` relations, the
//! `public_transport=stop_area` relations of their stops and platforms, the
//! `public_transport=station` objects of those and their `public_transport=stop_area_group`
//! relations. Each one is loaded, built and checked once, however many routes share it.
use rustc_hash::{FxHashMap, FxHashSet};

use super::entity_checker::{self, StopAreaMember};
use super::parse_status::ParseStatus;
use super::relation::{
    Member, Node, PublicTransportSet, RouteMaster, Station, StationGeometry, StopArea,
    StopAreaGroup, Tags,
};
use super::report::OsmType;
use super::{Parser, RelationData};

/// What a relation that is not a route is
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    RouteMaster,
    StopArea,
    StopAreaGroup,
    Station,
    Platform,
}

/// what the relation with these tags is. Only route masters are told apart when `ptv2`
/// is off: nothing else is linked to what is not a route
pub(super) fn kind<'a>(tags: impl Iterator<Item = (&'a str, &'a str)>, ptv2: bool) -> Option<Kind> {
    let mut kind = None;
    for tag in tags {
        match tag {
            ("type", "route_master") => return Some(Kind::RouteMaster),
            ("public_transport", "stop_area") if ptv2 => kind = Some(Kind::StopArea),
            ("public_transport", "stop_area_group") if ptv2 => kind = Some(Kind::StopAreaGroup),
            ("public_transport", "station") if ptv2 => kind = Some(Kind::Station),
            ("public_transport", "platform")
            | ("highway", "platform")
            | ("railway", "platform")
                if ptv2 && kind.is_none() =>
            {
                kind = Some(Kind::Platform)
            }
            _ => {}
        }
    }
    kind
}

fn tags_of(tags: &Tags) -> impl Iterator<Item = (&str, &str)> {
    tags.iter().map(|(k, v)| (k.as_str(), v.as_str()))
}

pub(super) const STATION: (&str, &str) = ("public_transport", "station");

fn is_station(tags: &Tags) -> bool {
    tags.get(STATION.0).map(String::as_str) == Some(STATION.1)
}

/// whether the way with these tags keeps its metadata: only the stations have theirs in
/// the output
pub(super) fn keeps_info(tags: &Tags) -> bool {
    is_station(tags)
}

/// The relations linked to the routes of a file, each sorted by id
#[derive(Clone, Default)]
pub(super) struct Linked {
    /// every `type=route_master` relation of the file
    route_masters: Vec<RelationData>,
    /// the stop areas that have a stop or platform of a route
    stop_areas: Vec<RelationData>,
    /// the station relations that are members of `stop_areas`
    stations: Vec<RelationData>,
    /// tags of platform relations that are members of `stop_areas`
    platform_tags: FxHashMap<u64, Tags>,
    /// the stop area groups that have one of `stop_areas`
    stop_area_groups: Vec<RelationData>,
    /// positions in `route_masters` of the masters of each of their relation members
    masters_of: FxHashMap<u64, Vec<usize>>,
    /// ids of the stop areas of each route
    stop_areas_of: FxHashMap<u64, Vec<u64>>,
    /// ids of the routes each member of `stop_areas` is a stop or platform of
    routes_of: FxHashMap<(OsmType, u64), Vec<u64>>,
    /// `route=*` of the `type=route` relations of the file, `None` for its other relations
    route_modes: FxHashMap<u64, Option<String>>,
}

fn is_stop_or_platform_role(role: &str) -> bool {
    matches!(
        role,
        "stop"
            | "stop_entry_only"
            | "stop_exit_only"
            | "platform"
            | "platform_entry_only"
            | "platform_exit_only"
    )
}

impl Linked {
    /// `candidates` are the relations of the file that `kind` knows, `routes` the ones loaded
    pub(super) fn new(
        routes: &[RelationData],
        mut candidates: Vec<RelationData>,
        route_modes: FxHashMap<u64, Option<String>>,
    ) -> Self {
        let mut linked = Linked {
            route_modes,
            ..Linked::default()
        };
        let mut routes_of: FxHashMap<(OsmType, u64), Vec<u64>> = FxHashMap::default();
        for route in routes {
            for member in route
                .members
                .iter()
                .filter(|m| is_stop_or_platform_role(&m.role))
            {
                let routes = routes_of.entry((member.osm_type, member.id)).or_default();
                if routes.last() != Some(&route.id) {
                    routes.push(route.id);
                }
            }
        }

        candidates.sort_by_key(|c| c.id);
        let (mut stations, mut groups, mut platforms) = (Vec::new(), Vec::new(), Vec::new());
        for candidate in candidates {
            match kind(tags_of(&candidate.tags), true) {
                Some(Kind::RouteMaster) => {
                    let pos = linked.route_masters.len();
                    let relations = candidate.members.iter();
                    for member in relations.filter(|m| m.osm_type == OsmType::Relation) {
                        let masters = linked.masters_of.entry(member.id).or_default();
                        if masters.last() != Some(&pos) {
                            masters.push(pos);
                        }
                    }
                    linked.route_masters.push(candidate);
                }
                Some(Kind::StopArea) => {
                    let mut routes: Vec<u64> = candidate
                        .members
                        .iter()
                        .filter_map(|m| routes_of.get(&(m.osm_type, m.id)))
                        .flatten()
                        .copied()
                        .collect();
                    if routes.is_empty() {
                        continue;
                    }
                    routes.sort_unstable();
                    routes.dedup();
                    for route in routes {
                        let areas = linked.stop_areas_of.entry(route).or_default();
                        areas.push(candidate.id);
                    }
                    for member in &candidate.members {
                        let key = (member.osm_type, member.id);
                        if let Some(routes) = routes_of.get(&key) {
                            linked.routes_of.insert(key, routes.clone());
                        }
                    }
                    linked.stop_areas.push(candidate);
                }
                Some(Kind::Station) => stations.push(candidate),
                Some(Kind::Platform) => platforms.push(candidate),
                Some(Kind::StopAreaGroup) => groups.push(candidate),
                None => {}
            }
        }

        let members: FxHashSet<u64> = linked
            .stop_areas
            .iter()
            .flat_map(|a| a.members.iter())
            .filter(|m| m.osm_type == OsmType::Relation)
            .map(|m| m.id)
            .collect();
        stations.retain(|s| members.contains(&s.id));
        linked.stations = stations;
        linked.platform_tags = platforms
            .into_iter()
            .filter(|p| members.contains(&p.id))
            .map(|p| (p.id, p.tags))
            .collect();
        let areas: FxHashSet<u64> = linked.stop_areas.iter().map(|a| a.id).collect();
        let has_area = |m: &Member| m.osm_type == OsmType::Relation && areas.contains(&m.id);
        groups.retain(|g| g.members.iter().any(has_area));
        linked.stop_area_groups = groups;
        linked
    }

    /// the ways to load, other than the ways of the routes
    pub(super) fn way_ids(&self) -> impl Iterator<Item = u64> + '_ {
        let relations = self.stop_areas.iter().chain(&self.stations);
        relations.flat_map(|r| r.ways.iter().map(|(id, _)| *id))
    }

    /// the nodes to load, other than the ones of the routes and of the ways
    pub(super) fn node_ids(&self) -> impl Iterator<Item = u64> + '_ {
        let stops = self.stop_areas.iter().flat_map(|r| r.stops.iter());
        stops.map(|(id, _)| *id)
    }

    /// the route masters a relation is a member of
    pub(super) fn masters_of(&self, relation: u64) -> Vec<RouteMaster> {
        let masters = self.masters_of.get(&relation).into_iter().flatten();
        masters
            .map(|at| route_master(&self.route_masters[*at]))
            .collect()
    }

    pub(super) fn stop_areas_of(&self, route: u64) -> Vec<u64> {
        self.stop_areas_of.get(&route).cloned().unwrap_or_default()
    }
}

fn route_master(data: &RelationData) -> RouteMaster {
    RouteMaster {
        id: data.id,
        tags: data.tags.clone(),
        info: data.info.clone(),
        members: data.members.clone(),
        checker: None,
    }
}

impl Parser {
    /// Like `get_public_transports`, with what is linked to the routes: every object is
    /// there once, and the routes have the ids of theirs
    pub fn get_public_transport_set(&self) -> PublicTransportSet {
        let linked = &self.linked;
        let check = self.options.check.is_some();
        let strict_2011 = self.options.check.as_ref().is_some_and(|c| c.strict_2011);
        let routes = self.get_public_transports();

        // the masters of the routes, and the ones of the modes loaded that have none
        let loaded: FxHashSet<u64> = self.relations.iter().map(|r| r.id).collect();
        let of_modes = |data: &RelationData| {
            let mode = data.tags.get("route_master");
            mode.is_some_and(|mode| self.options.modes.contains(mode))
        };
        let has_route = |data: &RelationData| {
            let mut members = data.members.iter();
            members.any(|m| m.osm_type == OsmType::Relation && loaded.contains(&m.id))
        };
        let masters = linked.route_masters.iter();
        let route_masters = masters
            .filter(|data| has_route(data) || of_modes(data))
            .map(|data| {
                let mut master = route_master(data);
                if check {
                    master.checker =
                        Some(entity_checker::route_master(&master, &linked.route_modes));
                }
                master
            })
            .collect();

        let mut groups_of: FxHashMap<u64, Vec<u64>> = FxHashMap::default();
        let stop_area_groups = linked.stop_area_groups.iter();
        let stop_area_groups = stop_area_groups
            .map(|data| {
                for member in &data.members {
                    if member.osm_type == OsmType::Relation {
                        let groups = groups_of.entry(member.id).or_default();
                        if groups.last() != Some(&data.id) {
                            groups.push(data.id);
                        }
                    }
                }
                let mut group = StopAreaGroup {
                    id: data.id,
                    tags: data.tags.clone(),
                    info: data.info.clone(),
                    members: data.members.clone(),
                    checker: None,
                };
                if check {
                    group.checker = Some(entity_checker::stop_area_group(&group));
                }
                group
            })
            .collect();

        let station_relations: FxHashMap<u64, &RelationData> =
            linked.stations.iter().map(|s| (s.id, s)).collect();
        let member_tags = |member: &Member| match member.osm_type {
            OsmType::Node => self.nodes.get(&member.id).map(|n| &n.tags),
            OsmType::Way => self.relations_ways.get(&member.id).map(|w| &w.tags),
            OsmType::Relation => station_relations
                .get(&member.id)
                .map(|r| &r.tags)
                .or_else(|| linked.platform_tags.get(&member.id)),
        };
        let mut station_ids = FxHashSet::default();
        let mut stop_areas = Vec::with_capacity(linked.stop_areas.len());
        for data in &linked.stop_areas {
            let members: Vec<StopAreaMember> = data
                .members
                .iter()
                .map(|member| StopAreaMember {
                    member,
                    tags: member_tags(member),
                    routes: linked
                        .routes_of
                        .get(&(member.osm_type, member.id))
                        .map_or(&[], Vec::as_slice),
                })
                .collect();
            let stations = members.iter().filter(|m| m.tags.is_some_and(is_station));
            let mut stations: Vec<(OsmType, u64)> =
                stations.map(|m| (m.member.osm_type, m.member.id)).collect();
            stations.sort_by_key(|(osm_type, id)| (osm_type.as_str(), *id));
            stations.dedup();
            station_ids.extend(stations.iter().copied());
            let mut area = StopArea {
                id: data.id,
                tags: data.tags.clone(),
                info: data.info.clone(),
                members: data.members.clone(),
                station_ids: stations,
                stop_area_group_ids: groups_of.remove(&data.id).unwrap_or_default(),
                checker: None,
            };
            if check {
                area.checker = Some(entity_checker::stop_area(&area, &members, strict_2011));
            }
            stop_areas.push(area);
        }

        let mut station_ids: Vec<(OsmType, u64)> = station_ids.into_iter().collect();
        station_ids.sort_by_key(|(osm_type, id)| (osm_type.as_str(), *id));
        let stations = station_ids.into_iter().map(|(osm_type, id)| {
            let mut station = match osm_type {
                OsmType::Node => self.station_node(id),
                OsmType::Way => self.station_way(id),
                OsmType::Relation => self.station_relation(station_relations[&id]),
            };
            if check {
                station.checker = Some(entity_checker::station(&station, strict_2011));
            }
            station
        });

        PublicTransportSet {
            routes,
            route_masters,
            stop_areas,
            stations: stations.collect(),
            stop_area_groups,
        }
    }

    fn station_node(&self, id: u64) -> Station {
        let node = &self.nodes[&id];
        Station {
            id,
            osm_type: OsmType::Node,
            tags: node.tags.clone(),
            info: Tags::default(),
            geometry: StationGeometry::Point((node.lon, node.lat)),
            checker: None,
        }
    }

    fn station_way(&self, id: u64) -> Station {
        let way = self.get_way_from(&self.relations_ways[&id]);
        Station {
            id,
            osm_type: OsmType::Way,
            geometry: station_geometry(way.polygons(0.0)),
            tags: way.tags,
            info: way.info,
            checker: None,
        }
    }

    fn station_relation(&self, data: &RelationData) -> Station {
        let relation = self.get_relation_from(data);
        Station {
            id: data.id,
            osm_type: OsmType::Relation,
            geometry: station_geometry(relation.polygons(0.0)),
            tags: relation.tags,
            info: relation.info,
            checker: None,
        }
    }
}

/// the outline of a station: `None` when its ways do not close
fn station_geometry((polygons, status): (Vec<Vec<Vec<Node>>>, ParseStatus)) -> StationGeometry {
    if status == ParseStatus::Broken || polygons.is_empty() {
        return StationGeometry::None;
    }
    let mut polygons = Parser::lonlat_polygons(polygons);
    if polygons.len() == 1 {
        StationGeometry::Polygon(polygons.remove(0))
    } else {
        StationGeometry::MultiPolygon(polygons)
    }
}
