use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::converter;
use super::options::{JoinGaps, Workarounds};
use super::parse_status::ParseStatus;
use super::report::{OsmType, Report};

/// Shared, cheaply-cloneable map of OSM tags / metadata.
/// Wrapped in `Arc` so materializing relations/ways/nodes from the cache
/// bumps a refcount instead of deep-copying the map.
pub type Tags = Arc<HashMap<String, String>>;

/// OSM node representation with all the relevant osm data (tags and id)
#[derive(Clone, Debug)]
pub struct Node {
    pub id: u64,
    pub tags: Tags,
    pub lat: f64,
    pub lon: f64,
    /// relation member role (e.g. `stop`, `platform`) when the node is a stop of a
    /// relation; empty for the nodes of a way
    pub role: String,
}

impl PartialEq for Node {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl Eq for Node {}

/// OSM way representation with all the relevant osm data (tags and ids of all ways and nodes)
#[derive(Clone, Debug)]
pub struct Way {
    pub id: u64,
    pub tags: Tags,
    pub info: Tags,
    pub nodes: Vec<Node>,
    /// relation member role (e.g. `outer`, `inner`) when the way is a member of a
    /// relation; empty for a standalone way
    pub role: String,
}

/// OSM relation representation with all the relevant osm data (tags and ids of relation and all ways and nodes)
#[derive(Clone, Debug)]
pub struct Relation {
    pub id: u64,
    pub tags: Tags,
    pub info: Tags,
    pub ways: Vec<Way>,
    pub stops: Vec<Node>,
    /// every member of the relation, in the order they are listed
    pub members: Vec<Member>,
    /// whether the relation is a member of a `type=route_master` relation of the file
    pub in_route_master: bool,
    /// the `type=route_master` relations of the file the relation is a member of
    pub route_masters: Vec<RouteMaster>,
    /// ids of the `public_transport=stop_area` relations of the file that have a stop or
    /// platform of the relation
    pub stop_area_ids: Vec<u64>,
}

/// A `type=route_master` relation
#[derive(Clone, Debug)]
pub struct RouteMaster {
    pub id: u64,
    pub tags: Tags,
    pub info: Tags,
    pub members: Vec<Member>,
    pub checker: Option<Report>,
}

/// A `type=public_transport` + `public_transport=stop_area` relation
#[derive(Clone, Debug)]
pub struct StopArea {
    pub id: u64,
    pub tags: Tags,
    pub info: Tags,
    pub members: Vec<Member>,
    pub station_ids: Vec<(OsmType, u64)>,
    pub stop_area_group_ids: Vec<u64>,
    pub checker: Option<Report>,
}

/// Geometry of a `public_transport=station` (node, closed way, or multipolygon relation)
#[derive(Clone, Debug, PartialEq)]
pub enum StationGeometry {
    Point(LonLat),
    Polygon(Polygon),
    MultiPolygon(Vec<Polygon>),
    None,
}

/// A `public_transport=station` node, closed way, or multipolygon relation
#[derive(Clone, Debug)]
pub struct Station {
    pub id: u64,
    pub osm_type: OsmType,
    pub tags: Tags,
    pub info: Tags,
    pub geometry: StationGeometry,
    pub checker: Option<Report>,
}

/// A `type=public_transport` + `public_transport=stop_area_group` relation
#[derive(Clone, Debug)]
pub struct StopAreaGroup {
    pub id: u64,
    pub tags: Tags,
    pub info: Tags,
    pub members: Vec<Member>,
    pub checker: Option<Report>,
}

/// Normalized set of all parsed PTv2 entities
#[derive(Clone, Debug, Default)]
pub struct PublicTransportSet {
    pub routes: Vec<PublicTransport>,
    pub route_masters: Vec<RouteMaster>,
    pub stop_areas: Vec<StopArea>,
    pub stations: Vec<Station>,
    pub stop_area_groups: Vec<StopAreaGroup>,
}

/// A member of a relation as listed in it. The way or node itself is in the `ways` or
/// `stops` of the relation when the file has it; relation members are not loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub osm_type: OsmType,
    pub id: u64,
    pub role: String,
}

/// the pieces of a route with its loops spliced in, and those loops
type Spliced = (Vec<Vec<Node>>, Vec<Vec<Node>>);
type LonLat = (f64, f64);
/// closed ring of coordinates (first == last)
type Ring = Vec<LonLat>;
/// polygon: one outer ring followed by its inner rings (holes)
type Polygon = Vec<Ring>;

/// Public transport simple model
#[derive(Clone, Debug)]
pub struct PublicTransport {
    /// osm id
    pub id: u64,
    /// osm tags of the public transport relation
    pub tags: Tags,
    /// osm metadata of the public transport relation
    pub info: Tags,
    /// stop nodes of the public transport relation with latlng and internal tags
    pub stops: Vec<Node>,
    /// geometry (linestring/multilinestring), best effort fixed. Empty when the converter
    /// is switched off or could not build a line
    pub geometry: Vec<Vec<LonLat>>,
    /// is the relation mapped as PTv2 asks; `None` when the checker is switched off
    pub checker: Option<Report>,
    /// workarounds applied to build the geometry; `None` when the converter is switched off
    pub converter: Option<Report>,
    /// itinerary way ids in the order the converter walked them to build `geometry`
    pub way_order: Vec<u64>,
    /// ids of `type=route_master` relations this route belongs to
    pub route_master_ids: Vec<u64>,
    /// ids of `public_transport=stop_area` relations linked to this route's stops/platforms
    pub stop_area_ids: Vec<u64>,
}

/// Area simple model
#[derive(Clone, Debug)]
pub struct Area {
    /// osm id
    pub id: u64,
    /// osm object type (n=node, w=way, r=relation)
    pub id_type: char,
    /// osm tags of the Area
    pub tags: Tags,
    /// osm metadata of the Area
    pub info: Tags,
    /// multipolygon geometry, best effort fixed: one polygon per `outer` ring (several
    /// when the area has exclaves), each followed by the `inner` rings (holes) it contains
    pub geometry: Vec<Polygon>,
    /// parse status, info on workarounds applied when parsing to fix semi-broken osm area
    pub parse_status: ParseStatus,
}

#[cfg(test)]
fn pointdistance(p1: &Node, p2: &Node) -> f64 {
    ((p1.lat - p2.lat).powf(2f64) + (p1.lon - p2.lon).powf(2f64)).sqrt()
}

#[cfg(test)]
fn edgedistance(w1: &Vec<Node>, w2: &Vec<Node>) -> f64 {
    let w1p1 = &w1[0];
    let w1p2 = &w1[w1.len() - 1];
    let w2p1 = &w2[0];
    let w2p2 = &w2[w2.len() - 1];
    [
        pointdistance(w1p1, w2p1),
        pointdistance(w1p2, w2p2),
        pointdistance(w1p1, w2p2),
        pointdistance(w1p2, w2p1),
    ]
    .iter()
    .fold(f64::INFINITY, |a, b| if a < *b { a } else { *b })
}

/// try to reverse directions in linestrings
/// to join segments into a single linestring
/// - This is normal in openstreetmap format
/// - Also ST_LineMerge() should do this already
fn first_pass(ways: &Vec<Vec<Node>>) -> Vec<Vec<Node>> {
    // try to flatten by joining most ways as possible
    let n = ways.len();
    let mut ordered_ways = vec![ways[0].clone()];
    for i in 1..n {
        let way = &ways[i];
        let prev = ordered_ways.last_mut().unwrap();
        // if its the first segment on the linestring,
        // try reversing it if it matches with the second
        if *prev == ways[i - 1] && (way[0] == prev[0] || way[way.len() - 1] == prev[0]) {
            prev.reverse();
        }
        let prev_end = prev[prev.len() - 1].id;
        // concat the second segment with the first one
        if prev_end == way[0].id {
            prev.extend_from_slice(&way[1..]);
        }
        // concat the second segment reversing it
        else if prev_end == way[way.len() - 1].id {
            prev.extend(way[..way.len() - 1].iter().rev().cloned());
        }
        // cannot form a single linestring, continue processing
        else {
            ordered_ways.push(way.clone());
        }
    }

    ordered_ways
}

/// Squared Euclidean distance between the closest endpoints of two ways.
#[inline]
fn edgedistance_sq(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> f64 {
    let d = |la1: f64, lo1: f64, la2: f64, lo2: f64| {
        let dla = la1 - la2;
        let dlo = lo1 - lo2;
        dla * dla + dlo * dlo
    };
    let d1 = d(a.0, a.1, b.0, b.1);
    let d2 = d(a.2, a.3, b.2, b.3);
    let d3 = d(a.0, a.1, b.2, b.3);
    let d4 = d(a.2, a.3, b.0, b.1);
    d1.min(d2).min(d3.min(d4))
}

fn way_endpoints(ways: &[Vec<Node>]) -> Vec<(f64, f64, f64, f64)> {
    ways.iter()
        .map(|w| {
            let first = &w[0];
            let last = &w[w.len() - 1];
            (first.lat, first.lon, last.lat, last.lon)
        })
        .collect()
}

fn sort_way_indices_exact(endpoints: &[(f64, f64, f64, f64)], start: usize) -> Option<Vec<usize>> {
    let mut remaining: Vec<usize> = (0..endpoints.len()).filter(|&i| i != start).collect();
    let mut sorted_indices = Vec::with_capacity(endpoints.len());
    sorted_indices.push(start);
    while !remaining.is_empty() {
        let last = endpoints[*sorted_indices.last().unwrap()];
        let mut mindist = f64::INFINITY;
        let mut min_pos = 0usize;
        for (pos, &idx) in remaining.iter().enumerate() {
            let dist = edgedistance_sq(endpoints[idx], last);
            if dist < mindist {
                mindist = dist;
                min_pos = pos;
                if dist == 0.0 {
                    break;
                }
            }
        }
        if mindist > 0.0 {
            return None;
        }
        sorted_indices.push(remaining.remove(min_pos));
    }
    Some(sorted_indices)
}

fn sort_way_indices(endpoints: &[(f64, f64, f64, f64)], start: usize) -> Vec<usize> {
    let mut remaining: Vec<usize> = (0..endpoints.len()).filter(|&i| i != start).collect();
    let mut sorted_indices = Vec::with_capacity(endpoints.len());
    sorted_indices.push(start);
    while !remaining.is_empty() {
        let last = endpoints[*sorted_indices.last().unwrap()];
        let mut mindist = f64::INFINITY;
        let mut min_pos = 0usize;
        for (pos, &idx) in remaining.iter().enumerate() {
            let dist = edgedistance_sq(endpoints[idx], last);
            if dist < mindist {
                mindist = dist;
                min_pos = pos;
                if dist == 0.0 {
                    break;
                }
            }
        }
        sorted_indices.push(remaining.remove(min_pos));
    }
    sorted_indices
}

/// move ways from one place to another to get the closest ones together
/// the first one is taken as important (the one that sets the direction)
/// Also joins the way if extreme points are the same
/// - This is not "expected" by osm. We are trying to fix the way now
/// - Nevertheless I think this is also done by ST_LineMerge()
///
/// TODO: this can probably be made with some std function like vec.sort(|nodesa, nodesb| edgedistance(nodesa, nodesb))
fn sort_ways(ways: &Vec<Vec<Node>>, start: usize) -> Vec<Vec<Node>> {
    let endpoints = way_endpoints(ways);
    sort_way_indices(&endpoints, start)
        .into_iter()
        .map(|i| ways[i].clone())
        .collect()
}

/// Check whether `first_pass` on `order.map(|i| &ways[i])` merges all ways into
/// a single piece, without cloning any `Vec<Node>`.
fn first_pass_merges_all(ways: &[Vec<Node>], order: &[usize]) -> bool {
    if order.len() <= 1 {
        return true;
    }
    let first = &ways[order[0]];
    let mut cur_start = first[0].id;
    let mut cur_end = first[first.len() - 1].id;
    let mut cur_len = first.len();
    for pos in 1..order.len() {
        let way = &ways[order[pos]];
        let w_start = way[0].id;
        let w_end = way[way.len() - 1].id;
        // Mirrors `ordered_ways.last() == ways[i - 1]` in `first_pass`:
        // always true at pos == 1; for pos >= 2 can only hold if cur_len == prev.len().
        if (pos == 1 || cur_len == ways[order[pos - 1]].len())
            && (w_start == cur_start || w_end == cur_start)
        {
            if pos == 1 {
                std::mem::swap(&mut cur_start, &mut cur_end);
            } else {
                // Rare degenerate case (all 1-node ways): fall back to exact check.
                let materialized: Vec<Vec<Node>> = order.iter().map(|&i| ways[i].clone()).collect();
                return first_pass(&materialized).len() == 1;
            }
        }
        if cur_end == w_start {
            cur_end = w_end;
            cur_len += way.len() - 1;
        } else if cur_end == w_end {
            cur_end = w_start;
            cur_len += way.len() - 1;
        } else {
            return false;
        }
    }
    true
}

/// Check whether `join_ways` on `order.map(|i| &ways[i])` merges all ways into
/// a single piece within `tolerance`, without cloning any `Vec<Node>`.
fn join_ways_merges_all(ways: &[Vec<Node>], order: &[usize], tolerance: f64) -> bool {
    if order.len() <= 1 {
        return true;
    }
    if tolerance <= 0.0 {
        return false;
    }
    let first = &ways[order[0]];
    let mut cur_first = &first[0];
    let mut cur_last = &first[first.len() - 1];
    for &idx in &order[1..] {
        let w = &ways[idx];
        let w_first = &w[0];
        let w_last = &w[w.len() - 1];
        if dist_haversine(cur_last, w_first) < tolerance {
            cur_last = w_last;
        } else if dist_haversine(cur_last, w_last) < tolerance {
            cur_last = w_first;
        } else if dist_haversine(cur_first, w_first) < tolerance {
            cur_first = cur_last;
            cur_last = w_last;
        } else if dist_haversine(cur_first, w_last) < tolerance {
            cur_first = cur_last;
            cur_last = w_first;
        } else {
            return false;
        }
    }
    true
}

/// index of the first way with a free endpoint: a first or last node shared with
/// no endpoint of any other way, i.e. a candidate end of the chain
fn way_with_free_endpoint(ways: &[Vec<Node>]) -> Option<usize> {
    let is_free = |i: usize, node: &Node| {
        ways.iter()
            .enumerate()
            .all(|(j, w)| j == i || (w[0] != *node && w[w.len() - 1] != *node))
    };
    (0..ways.len()).find(|&i| {
        let w = &ways[i];
        is_free(i, &w[0]) || is_free(i, &w[w.len() - 1])
    })
}

/// calculate haversine distance between two nodes
pub(super) fn dist_haversine(p1: &Node, p2: &Node) -> f64 {
    let lon1 = p1.lon;
    let lat1 = p1.lat;
    let lon2 = p2.lon;
    let lat2 = p2.lat;

    let radius = 6_371_000_f64; // meters
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat / 2_f64).sin() * (dlat / 2_f64).sin()
        + lat1.to_radians().cos()
            * lat2.to_radians().cos()
            * (dlon / 2_f64).sin()
            * (dlon / 2_f64).sin();
    let c = 2_f64 * a.sqrt().atan2((1_f64 - a).sqrt());
    radius * c
}

/// Join adjacent ways that have their extreme points
/// closer than <tolerance> in meters
/// - This is not "expected". We are trying to fix the way now
/// - This is not done by ST_LineMerge()
/// - I'm not sure if this conserves the direction from first to last
fn join_ways(ways: &Vec<Vec<Node>>, tolerance: f64) -> (Vec<Vec<Node>>, Vec<(Node, Node)>) {
    let mut joined = vec![ways[0].clone()];
    // the nodes on each side of the gaps that were joined
    let mut gaps = Vec::new();
    for w in &ways[1..] {
        let last = joined.last_mut().unwrap();
        let last_end = &last[last.len() - 1];
        let (w_start, w_end) = (&w[0], &w[w.len() - 1]);
        if dist_haversine(last_end, w_start) < tolerance {
            if last_end != w_start {
                gaps.push((last_end.clone(), w_start.clone()));
                last.extend_from_slice(w);
            } else {
                last.extend_from_slice(&w[1..]);
            }
        } else if dist_haversine(last_end, w_end) < tolerance {
            if last_end != w_end {
                gaps.push((last_end.clone(), w_end.clone()));
                last.extend(w.iter().rev().cloned());
            } else {
                last.extend(w[..w.len() - 1].iter().rev().cloned());
            }
        } else if dist_haversine(&last[0], w_start) < tolerance {
            if last[0] != *w_start {
                gaps.push((last[0].clone(), w_start.clone()));
                last.reverse();
                last.extend_from_slice(w);
            } else {
                last.reverse();
                last.extend_from_slice(&w[1..]);
            }
        } else if dist_haversine(&last[0], w_end) < tolerance {
            if last[0] != *w_end {
                gaps.push((last[0].clone(), w_end.clone()));
                last.reverse();
                last.extend(w.iter().rev().cloned());
            } else {
                last.reverse();
                last.extend(w[..w.len() - 1].iter().rev().cloned());
            }
        } else {
            joined.push(w.clone());
        }
    }
    (joined, gaps)
}

pub(super) fn way_length(way: &[Node]) -> f64 {
    way.windows(2).map(|w| dist_haversine(&w[0], &w[1])).sum()
}

/// splice every closed piece (a loop the route goes round, e.g. a turnaround
/// block, whose members are listed apart from the rest of the route) into
/// another piece at the first node they share, so the route leaves its path,
/// goes round the loop and continues from the same node. Shorter loops (in metres) go first,
/// so a detour is spliced into a circular route and not the other way round, and
/// a loop goes after the loops already spliced at the same node. Returns the pieces
/// and the loops spliced into them. `None` when no closed piece touches another one.
fn splice_loops(pieces: &[Vec<Node>]) -> Option<Spliced> {
    if !pieces.iter().any(|p| is_closed(p)) {
        return None;
    }
    let mut pieces = pieces.to_vec();
    let mut spliced = Vec::new();
    'splice: loop {
        let mut rings: Vec<(usize, f64)> = (0..pieces.len())
            .filter(|&r| is_closed(&pieces[r]))
            .map(|r| (r, way_length(&pieces[r])))
            .collect();
        if rings.is_empty() {
            break;
        }
        rings.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (r, _) in rings {
            let mut ring_pos: FxHashMap<u64, usize> =
                FxHashMap::with_capacity_and_hasher(pieces[r].len(), Default::default());
            for (k, m) in pieces[r].iter().enumerate() {
                ring_pos.entry(m.id).or_insert(k);
            }
            for t in (0..pieces.len()).filter(|&t| t != r) {
                let shared = pieces[t]
                    .iter()
                    .enumerate()
                    .find_map(|(j, node)| ring_pos.get(&node.id).map(|&k| (j, k)));
                if let Some((j, k)) = shared {
                    let j = pieces[t].iter().rposition(|m| *m == pieces[t][j]).unwrap();
                    let ring = pieces.remove(r);
                    let t = if t > r { t - 1 } else { t };
                    // rotate the loop so it starts and ends at the shared node
                    let mut rotated = ring[k..].to_vec();
                    rotated.extend_from_slice(&ring[1..=k]);
                    let tail = pieces[t].split_off(j + 1);
                    pieces[t].extend_from_slice(&rotated[1..]);
                    pieces[t].extend(tail);
                    spliced.push(rotated);
                    continue 'splice;
                }
            }
        }
        break;
    }
    if spliced.is_empty() {
        None
    } else {
        Some((pieces, spliced))
    }
}

/// A line built from the ways of a route, and what was done to build it
pub(super) struct Line {
    pub(super) ways: Vec<Vec<Node>>,
    pub(super) status: ParseStatus,
    /// whether the ways were reordered
    pub(super) sorted: bool,
    /// the nodes on each side of the gaps that were joined
    pub(super) gaps: Vec<(Node, Node)>,
    /// loops listed apart from the route that were spliced into it
    pub(super) loops: Vec<Vec<Node>>,
    /// dead ends driven out and back, from the dead end to the junction, and their length
    pub(super) spurs: Vec<(Vec<Node>, f64)>,
    /// index of the ways that were left out
    pub(super) removed: Vec<usize>,
    /// roundabouts listed whole that were cut: the index of the way, the node the
    /// route enters it by and the node it leaves it by
    pub(super) roundabouts: Vec<(usize, Node, Node)>,
}

impl Line {
    fn new(ways: Vec<Vec<Node>>, status: ParseStatus) -> Self {
        Line {
            ways,
            sorted: matches!(status, ParseStatus::Sorted | ParseStatus::JoinedSorted),
            status,
            gaps: Vec::new(),
            loops: Vec::new(),
            spurs: Vec::new(),
            removed: Vec::new(),
            roundabouts: Vec::new(),
        }
    }

    fn broken() -> Self {
        Line::new(Vec::new(), ParseStatus::Broken)
    }

    fn joined((ways, gaps): (Vec<Vec<Node>>, Vec<(Node, Node)>), status: ParseStatus) -> Self {
        let status = if gaps.is_empty() {
            match status {
                ParseStatus::Joined => ParseStatus::Ok,
                ParseStatus::JoinedSorted => ParseStatus::Sorted,
                other => other,
            }
        } else {
            status
        };
        Line {
            gaps,
            ..Line::new(ways, status)
        }
    }

    fn is_broken(&self) -> bool {
        self.status == ParseStatus::Broken
    }

    fn length(&self) -> f64 {
        self.ways.iter().map(|w| way_length(w)).sum()
    }
}

/// `tolerance` is the longest gap to join here (0 for none): `workarounds.join_gaps`
/// is only tried once no line is found without joining
fn sort_and_join(ways: &Vec<Vec<Node>>, tolerance: f64, workarounds: &Workarounds) -> Line {
    if ways.is_empty() {
        return Line::broken();
    }
    let passed = first_pass(ways);
    if passed.len() == 1 {
        return Line::new(passed, ParseStatus::Ok);
    }
    let sorted = workarounds.sort.then(|| sort_ways(&passed, 0));
    let sorted_passed = sorted.as_ref().map(first_pass);
    if sorted_passed.as_ref().is_some_and(|s| s.len() == 1) {
        return Line::new(sorted_passed.unwrap(), ParseStatus::Sorted);
    }
    // the greedy nearest-neighbour walk from the first way never reaches the
    // other side when that way is in the middle of the route: retry from a way
    // that has a free endpoint, which is where a chain can start
    let resorted = way_with_free_endpoint(&passed)
        .filter(|&i| i != 0 && workarounds.sort)
        .map(|start| sort_ways(&passed, start));
    if let Some(resorted) = &resorted {
        let resorted_passed = first_pass(resorted);
        if resorted_passed.len() == 1 {
            return Line::new(resorted_passed, ParseStatus::Sorted);
        }
    }
    // a loop listed apart from the route (it is entered from the middle of the
    // chain, so no sort can put it in place): splice it in and start over. Its
    // ways may only close into a loop once sorted
    let mut spliced = None;
    let splice_into = std::iter::once(&passed)
        .chain(&sorted_passed)
        .filter(|_| workarounds.splice_loops);
    for pieces in splice_into {
        if let Some((pieces, mut loops)) = splice_loops(pieces) {
            let mut line = sort_and_join(&pieces, tolerance, workarounds);
            if !line.is_broken() {
                loops.append(&mut line.loops);
                line.loops = loops;
                line.status = ParseStatus::Sorted.combine(line.status);
                if line.status == ParseStatus::Sorted {
                    return line;
                }
                spliced = Some(line);
                break;
            }
        }
    }
    // join the original sort first so a route that joined before keeps joining,
    // then the resort as a last resort
    let joined = if tolerance > 0.0 {
        let mut joins = vec![(&passed, ParseStatus::Joined)];
        if let Some(sorted) = &sorted {
            joins.push((sorted, ParseStatus::JoinedSorted));
        }
        if let Some(resorted) = &resorted {
            joins.push((resorted, ParseStatus::JoinedSorted));
        }
        joins
            .into_iter()
            .map(|(w, status)| Line::joined(join_ways(w, tolerance), status))
            .find(|j| j.ways.len() == 1)
    } else {
        None
    };
    // both jump over gaps: keep the shorter line, i.e. the shorter jumps
    match (spliced, joined) {
        (Some(s), Some(j)) if s.length() < j.length() => s,
        (_, Some(j)) => j,
        (Some(s), None) => s,
        (None, None) => Line::broken(),
    }
}

fn sort_from_any_start(ways: &Vec<Vec<Node>>, tolerance: f64, workarounds: &Workarounds) -> Line {
    let found = sort_and_join(ways, tolerance, workarounds);
    if !found.is_broken() || ways.is_empty() || !workarounds.sort {
        return found;
    }
    // the greedy walk can also strand pieces from those starts (a spur, a gap
    // reached too early): try it from every piece
    let passed = first_pass(ways);
    let endpoints = way_endpoints(&passed);
    if tolerance <= 0.0 {
        for start in 1..passed.len() {
            let Some(order) = sort_way_indices_exact(&endpoints, start) else {
                continue;
            };
            if first_pass_merges_all(&passed, &order) {
                let resorted: Vec<Vec<Node>> =
                    order.into_iter().map(|i| passed[i].clone()).collect();
                return Line::new(first_pass(&resorted), ParseStatus::Sorted);
            }
        }
        return Line::broken();
    }
    for start in 1..passed.len() {
        let order = sort_way_indices(&endpoints, start);
        if first_pass_merges_all(&passed, &order) {
            let resorted: Vec<Vec<Node>> = order.into_iter().map(|i| passed[i].clone()).collect();
            return Line::new(first_pass(&resorted), ParseStatus::Sorted);
        }
        if join_ways_merges_all(&passed, &order, tolerance) {
            let resorted: Vec<Vec<Node>> = order.into_iter().map(|i| passed[i].clone()).collect();
            return Line::joined(join_ways(&resorted, tolerance), ParseStatus::JoinedSorted);
        }
    }
    Line::broken()
}

/// `sort_from_any_start`, also tried on the ways joined into chains wherever
/// exactly two of them end at a node, so gaps are only jumped between chains
/// and not from the middle of one. The shorter line is kept
fn sort_chained(ways: &Vec<Vec<Node>>, tolerance: f64, workarounds: &Workarounds) -> Line {
    let found = sort_from_any_start(ways, tolerance, workarounds);
    let jumps = matches!(
        found.status,
        ParseStatus::Joined | ParseStatus::JoinedSorted | ParseStatus::Broken
    );
    if tolerance <= 0.0 || ways.is_empty() || !jumps || !workarounds.sort {
        return found;
    }
    let mut chained = sort_from_any_start(&chain_ways(ways), tolerance, workarounds);
    if !chained.is_broken() && (found.is_broken() || chained.length() < found.length()) {
        chained.status = ParseStatus::JoinedSorted;
        chained.sorted = true;
        return chained;
    }
    found
}

/// the pieces of `first_pass` joined at every node where exactly two of them
/// end, whatever the order they are listed in
fn chain_ways(ways: &Vec<Vec<Node>>) -> Vec<Vec<Node>> {
    let mut pieces = first_pass(ways);
    loop {
        let mut ends: HashMap<u64, Vec<usize>> = HashMap::new();
        for (i, p) in pieces.iter().enumerate() {
            ends.entry(p[0].id).or_default().push(i);
            ends.entry(p[p.len() - 1].id).or_default().push(i);
        }
        let pair = ends
            .iter()
            .filter(|(_, at)| at.len() == 2 && at[0] != at[1])
            .map(|(&node, at)| (at[0], at[1], node))
            .min();
        let Some((a, b, node)) = pair else {
            return pieces;
        };
        let mut tail = pieces.remove(b);
        if pieces[a][0].id == node {
            pieces[a].reverse();
        }
        if tail[0].id != node {
            tail.reverse();
        }
        pieces[a].extend(tail.into_iter().skip(1));
    }
}

fn flatten_ways(ways: &Vec<Vec<Node>>, tolerance: f64) -> (Vec<Vec<Node>>, ParseStatus) {
    flatten_ways_oneway(ways, tolerance, &HashSet::new())
}

/// `flatten_ways` knowing the steps (from node id, to node id) the one-way ways
/// allow, which are never driven out and back
fn flatten_ways_oneway(
    ways: &Vec<Vec<Node>>,
    tolerance: f64,
    oneway: &HashSet<(u64, u64)>,
) -> (Vec<Vec<Node>>, ParseStatus) {
    let workarounds = Workarounds {
        join_gaps: Some(JoinGaps {
            max_gap_m: tolerance,
        }),
        ..Workarounds::default()
    };
    let line = convert_ways(ways, &workarounds, oneway);
    (line.ways, line.status)
}

/// the line through `ways`, using only the `workarounds` that are on. `oneway` has
/// the steps (from node id, to node id) the one-way ways allow, which are never
/// driven out and back
fn convert_ways(
    ways: &Vec<Vec<Node>>,
    workarounds: &Workarounds,
    oneway: &HashSet<(u64, u64)>,
) -> Line {
    // a roundabout listed whole is driven from its entry to its exit only. The
    // route may be listed from its last way to its first, which swaps the entry
    // and the exit: keep the cut that drives less one-way length the wrong way
    let mut best: Option<(f64, Line)> = None;
    for reversed in [false, true] {
        if !workarounds.cut_roundabouts {
            break;
        }
        let Some(cut) = cut_roundabouts(ways, oneway, reversed) else {
            break;
        };
        let mut line = convert_whole_ways(&cut, workarounds, oneway);
        if line.is_broken() {
            continue;
        }
        let arcs = cut.iter().enumerate().filter(|(i, arc)| **arc != ways[*i]);
        line.roundabouts = arcs
            .map(|(i, arc)| (i, arc[0].clone(), arc[arc.len() - 1].clone()))
            .collect();
        let (along, against) = oneway_lengths(&line.ways, oneway);
        let wrong = along.min(against);
        if best.as_ref().is_none_or(|(w, _)| wrong < *w) {
            best = Some((wrong, line));
        }
        if wrong == 0.0 {
            break;
        }
    }
    match best {
        Some((_, line)) => line,
        None => convert_whole_ways(ways, workarounds, oneway),
    }
}

/// `ways` with every closed one-way way (a roundabout) cut down to the arc the
/// route drives: in the direction of the roundabout, from the node where the way
/// listed before it ends to the node where the way listed after it ends (the
/// other way round when `reversed`). When those do not touch it, the two nodes
/// where other ways end on it are used. A roundabout with no such pair of nodes
/// (the route starts on it, or turns around it) is left whole. `None` when no
/// way is cut
fn cut_roundabouts(
    ways: &[Vec<Node>],
    oneway: &HashSet<(u64, u64)>,
    reversed: bool,
) -> Option<Vec<Vec<Node>>> {
    let mut cut: Option<Vec<Vec<Node>>> = None;
    for (i, way) in ways.iter().enumerate() {
        if !is_closed(way) {
            continue;
        }
        let mut ring = way[..way.len() - 1].to_vec();
        if oneway.contains(&(way[1].id, way[0].id)) {
            ring.reverse();
        } else if !oneway.contains(&(way[0].id, way[1].id)) {
            continue;
        }
        // where on the ring another way connects to it: at one of its end nodes,
        // or at any node when it is closed too
        let touch = |other: &Vec<Node>| {
            let ends = if is_closed(other) {
                &other[..]
            } else {
                &[other[0].clone(), other[other.len() - 1].clone()][..]
            };
            ring.iter().position(|node| ends.contains(node))
        };
        let before = i.checked_sub(1).and_then(|j| touch(&ways[j]));
        let after = ways.get(i + 1).and_then(touch);
        let (mut entry, mut exit) = match (before, after) {
            (Some(entry), Some(exit)) => (entry, exit),
            _ => {
                let mut touched: Vec<usize> = Vec::new();
                let others = (0..ways.len()).filter(|&j| j != i && ways[j] != *way);
                for at in others.filter_map(|j| touch(&ways[j])) {
                    if !touched.contains(&at) {
                        touched.push(at);
                    }
                }
                match touched[..] {
                    [entry, exit] => (entry, exit),
                    _ => continue,
                }
            }
        };
        if reversed {
            std::mem::swap(&mut entry, &mut exit);
        }
        if entry == exit {
            continue;
        }
        ring.rotate_left(entry);
        ring.truncate((exit + ring.len() - entry) % ring.len() + 1);
        cut.get_or_insert_with(|| ways.to_vec())[i] = ring;
    }
    cut
}

/// `convert_ways` driving every way from one end to the other
fn convert_whole_ways(
    ways: &Vec<Vec<Node>>,
    workarounds: &Workarounds,
    oneway: &HashSet<(u64, u64)>,
) -> Line {
    let tolerance = workarounds.max_gap_m();
    let line = flatten_all_ways(ways, workarounds, oneway);
    if !line.is_broken() {
        return line;
    }
    // one small way too many (a link at a junction, a leftover of an old
    // itinerary) is enough to leave a route with no single line through it.
    // Removing one way or one node-connected group can drop at most one
    // tolerance-connected component, so with >= 3 components nothing can work.
    let removable = match &workarounds.remove_ways {
        Some(remove) if count_components(ways, tolerance) <= remove.max_components => {
            removable(ways, remove.max_length_share)
        }
        _ => Vec::new(),
    };
    for (removed, status) in removable {
        if !is_connected_excluding(ways, &removed, tolerance) {
            continue;
        }
        let rest: Vec<Vec<Node>> = (0..ways.len())
            .filter(|i| !removed.contains(i))
            .map(|i| ways[i].clone())
            .collect();
        let line = flatten_all_ways(&rest, workarounds, oneway);
        if !line.is_broken() {
            return Line {
                status,
                removed,
                ..line
            };
        }
    }
    // a way listed twice is nearly always a place the route goes through twice,
    // but it can also be a mistake: try with every way once
    let rest = without_repeats(ways);
    if workarounds.remove_duplicates && rest.len() < ways.len() {
        let line = flatten_all_ways(&rest, workarounds, oneway);
        if !line.is_broken() {
            return Line {
                status: ParseStatus::DuplicatesRemoved,
                ..line
            };
        }
    }
    Line::broken()
}

/// `ways` keeping only the first time each way is listed (the same nodes, in
/// either direction)
fn without_repeats(ways: &[Vec<Node>]) -> Vec<Vec<Node>> {
    let same = |a: &Vec<Node>, b: &Vec<Node>| a == b || a.iter().eq(b.iter().rev());
    (0..ways.len())
        .filter(|&i| !ways[..i].iter().any(|w| same(w, &ways[i])))
        .map(|i| ways[i].clone())
        .collect()
}

/// what can be left out of `ways` when they do not flatten, shortest first: one
/// way, or one group of ways sharing no node with the rest (never the longest
/// group), at most the share `max_length_share` of the total length. Each comes with the
/// status to report: `WayRemoved` for a way that touches other ways,
/// `GroupRemoved` for a disconnected group (also of one way)
fn removable(ways: &[Vec<Node>], max_length_share: f64) -> Vec<(Vec<usize>, ParseStatus)> {
    let lengths: Vec<f64> = ways.iter().map(|w| way_length(w)).collect();
    let limit = max_length_share * lengths.iter().sum::<f64>();
    // group[i]: smallest index of a way connected to way i through shared nodes
    let mut group: Vec<usize> = (0..ways.len()).collect();
    let mut on_way: HashMap<u64, usize> = HashMap::new();
    for (i, way) in ways.iter().enumerate() {
        for node in way {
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
    let members = |g: usize| -> Vec<usize> { (0..ways.len()).filter(|&i| group[i] == g).collect() };
    let length = |idx: &[usize]| -> f64 { idx.iter().map(|&i| lengths[i]).sum() };
    let mut groups: Vec<Vec<usize>> = (0..ways.len())
        .filter(|&i| group[i] == i)
        .map(members)
        .collect();
    groups.sort_by(|a, b| length(a).total_cmp(&length(b)));
    groups.pop();
    // a way with one node is cut by the extract: how long it is is not known
    groups.retain(|g| g.iter().all(|&i| ways[i].len() > 1));
    let mut out: Vec<(Vec<usize>, ParseStatus)> = groups
        .into_iter()
        .map(|g| (g, ParseStatus::GroupRemoved))
        .collect();
    // a connected way only gets in the way where the route branches (a node on
    // three or more ways) or as a stub (an end on no other way)
    let mut uses: HashMap<u64, usize> = HashMap::new();
    for way in ways {
        let mut ids: Vec<u64> = way.iter().map(|n| n.id).collect();
        ids.sort_unstable();
        ids.dedup();
        for id in ids {
            *uses.entry(id).or_insert(0) += 1;
        }
    }
    for (i, way) in ways.iter().enumerate() {
        let stub = uses[&way[0].id] == 1 || uses[&way[way.len() - 1].id] == 1;
        if way.len() > 1
            && members(group[i]).len() > 1
            && (stub || way.iter().any(|n| uses[&n.id] > 2))
        {
            out.push((vec![i], ParseStatus::WayRemoved));
        }
    }
    out.retain(|(idx, _)| length(idx) <= limit);
    out.sort_by(|a, b| length(&a.0).total_cmp(&length(&b.0)));
    out
}

/// `flatten_ways` using every way: a line with no gap joined comes first,
/// whichever step finds it
fn flatten_all_ways(
    ways: &Vec<Vec<Node>>,
    workarounds: &Workarounds,
    oneway: &HashSet<(u64, u64)>,
) -> Line {
    let tolerance = workarounds.max_gap_m();
    let mut spurs_cache: Option<Vec<SpursDrivenBack>> = None;
    let line = flatten_joining(ways, 0.0, workarounds, oneway, &mut spurs_cache);
    if !line.is_broken() || tolerance <= 0.0 {
        return line;
    }
    flatten_joining(ways, tolerance, workarounds, oneway, &mut spurs_cache)
}

/// Count connected components of `ways` (excluding `excluded`) under shared
/// nodes (plus endpoint pairs closer than `tolerance` meters when `tolerance > 0`).
fn count_components_excluding(ways: &[Vec<Node>], excluded: &[usize], tolerance: f64) -> usize {
    let active: Vec<usize> = (0..ways.len()).filter(|i| !excluded.contains(i)).collect();
    let n = active.len();
    if n <= 1 {
        return n;
    }
    let mut parent: Vec<usize> = (0..n).collect();
    let find = |parent: &mut Vec<usize>, mut x: usize| -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    };
    let mut components = n;
    let mut on_node: FxHashMap<u64, usize> = FxHashMap::default();
    let mut junctions: Vec<(usize, &Node)> = Vec::new();
    for (pos, &way_idx) in active.iter().enumerate() {
        let w = &ways[way_idx];
        let last_k = w.len().saturating_sub(1);
        for (k, node) in w.iter().enumerate() {
            match on_node.entry(node.id) {
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(pos);
                }
                std::collections::hash_map::Entry::Occupied(e) => {
                    let other = *e.get();
                    if tolerance > 0.0 && k > 0 && k < last_k && other != pos {
                        junctions.push((pos, node));
                    }
                    let ra = find(&mut parent, pos);
                    let rb = find(&mut parent, other);
                    if ra != rb {
                        parent[ra] = rb;
                        components -= 1;
                        if components == 1 {
                            return 1;
                        }
                    }
                }
            }
        }
    }
    if tolerance <= 0.0 {
        return components;
    }
    // Check proximity between endpoints (and interior junction nodes, which
    // out_and_back_spurs may expose as endpoints) across different components.
    // Group by component so nodes in the same component are never compared.
    let lat_tol = tolerance / 111_000.0 + 1e-4;
    let mut comp_probes: FxHashMap<usize, Vec<&Node>> = FxHashMap::default();
    let mut seen_probe: FxHashSet<(usize, u64)> = FxHashSet::default();
    for (pos, &idx) in active.iter().enumerate() {
        let root = find(&mut parent, pos);
        let w = &ways[idx];
        let entry = comp_probes.entry(root).or_default();
        if seen_probe.insert((root, w[0].id)) {
            entry.push(&w[0]);
        }
        if w.len() > 1 && seen_probe.insert((root, w[w.len() - 1].id)) {
            entry.push(&w[w.len() - 1]);
        }
    }
    for (pos, node) in junctions {
        let root = find(&mut parent, pos);
        if seen_probe.insert((root, node.id)) {
            comp_probes.entry(root).or_default().push(node);
        }
    }
    let groups: Vec<(usize, Vec<&Node>)> = comp_probes.into_iter().collect();
    for (a, (ra_orig, nodes_a)) in groups.iter().enumerate() {
        for (rb_orig, nodes_b) in groups.iter().skip(a + 1) {
            let ri = find(&mut parent, *ra_orig);
            let rj = find(&mut parent, *rb_orig);
            if ri == rj {
                continue;
            }
            let connected = nodes_a.iter().any(|p| {
                nodes_b
                    .iter()
                    .any(|q| (p.lat - q.lat).abs() <= lat_tol && dist_haversine(p, q) < tolerance)
            });
            if connected {
                parent[ri] = rj;
                components -= 1;
                if components == 1 {
                    return 1;
                }
            }
        }
    }
    components
}

pub(super) fn count_components(ways: &[Vec<Node>], tolerance: f64) -> usize {
    count_components_excluding(ways, &[], tolerance)
}

fn is_connected_excluding(ways: &[Vec<Node>], excluded: &[usize], tolerance: f64) -> bool {
    count_components_excluding(ways, excluded, tolerance) <= 1
}

/// `flatten_all_ways` joining the gaps shorter than `tolerance` (none when 0)
fn flatten_joining(
    ways: &Vec<Vec<Node>>,
    tolerance: f64,
    workarounds: &Workarounds,
    oneway: &HashSet<(u64, u64)>,
    spurs_cache: &mut Option<Vec<SpursDrivenBack>>,
) -> Line {
    if ways.is_empty() || !is_connected_excluding(ways, &[], tolerance) {
        return Line::broken();
    }
    let line = sort_chained(ways, tolerance, workarounds);
    if !line.is_broken() {
        return line;
    }
    let Some(drive_back) = &workarounds.drive_back_spurs else {
        return Line::broken();
    };
    // a dead-end street the route goes into and back out of is often listed once
    let rewrites = spurs_cache
        .get_or_insert_with(|| out_and_back_spurs(ways, oneway, drive_back.max_length_share));
    for rewrite in rewrites.iter() {
        let pieces = first_pass(&rewrite.ways);
        let (pieces, loops) = splice_loops(&pieces).unwrap_or((pieces, Vec::new()));
        let mut line = sort_chained(&pieces, tolerance, workarounds);
        if !line.is_broken() {
            // the out-and-backs are spliced like loops, but are not loops of the route
            let spur_edges: FxHashSet<(u64, u64)> =
                rewrite.spurs.iter().flat_map(|s| edges(&s.0)).collect();
            let mut loops: Vec<Vec<Node>> = loops
                .into_iter()
                .filter(|l| !edges(l).all(|e| spur_edges.contains(&e)))
                .collect();
            loops.append(&mut line.loops);
            line.loops = loops;
            line.spurs = rewrite.spurs.clone();
            line.sorted |= line.loops.is_empty() && line.spurs.is_empty();
            line.status = ParseStatus::Sorted.combine(line.status);
            return line;
        }
    }
    Line::broken()
}

/// the steps between the nodes of a way, whichever the direction
pub(super) fn edges(nodes: &[Node]) -> impl Iterator<Item = (u64, u64)> + '_ {
    nodes
        .windows(2)
        .map(|w| (w[0].id.min(w[1].id), w[0].id.max(w[1].id)))
}

/// `ways` rewritten to drive dead ends out and back
struct SpursDrivenBack {
    ways: Vec<Vec<Node>>,
    /// the nodes of each dead end driven back, from the dead end to the junction, and its length
    spurs: Vec<(Vec<Node>, f64)>,
}

/// candidate rewrites of `ways` where dead-end spurs listed once (a chain of ways
/// from a node no other way touches back to a junction, possibly the middle of a
/// way) become loops that drive to the dead end and back from the junction. All
/// but at most two spurs (the ends of the route) are turned around, and only
/// when that leaves at most two nodes with an odd number of passes, so the ways
/// can form a single line. A spur with a step of `oneway` on it is never turned
/// around: the vehicle cannot come back along a one-way street. At most the share
/// `max_length_share` of the route length is driven back
fn out_and_back_spurs(
    ways: &[Vec<Node>],
    oneway: &HashSet<(u64, u64)>,
    max_length_share: f64,
) -> Vec<SpursDrivenBack> {
    let ids = |nodes: &[Node]| -> Vec<u64> {
        let fwd: Vec<u64> = nodes.iter().map(|n| n.id).collect();
        let rev: Vec<u64> = fwd.iter().rev().cloned().collect();
        fwd.min(rev)
    };
    // number of distinct ways each node is on, and how often each way is listed
    let mut listed: FxHashMap<Vec<u64>, usize> = FxHashMap::default();
    for w in ways {
        *listed.entry(ids(w)).or_insert(0) += 1;
    }
    let mut on_ways: FxHashMap<u64, usize> = FxHashMap::default();
    for key in listed.keys() {
        let mut seen: Vec<u64> = key.clone();
        seen.sort_unstable();
        seen.dedup();
        for id in seen {
            *on_ways.entry(id).or_insert(0) += 1;
        }
    }
    // cut the ways into segments between junctions: (way, first node, last node)
    let mut segments: Vec<(usize, usize, usize)> = Vec::new();
    let mut in_way_counts: FxHashMap<u64, usize> = FxHashMap::default();
    for (i, w) in ways.iter().enumerate() {
        in_way_counts.clear();
        for m in w {
            *in_way_counts.entry(m.id).or_insert(0) += 1;
        }
        let cuts: Vec<usize> = (0..w.len())
            .filter(|&k| {
                k == 0 || k == w.len() - 1 || on_ways[&w[k].id] > 1 || in_way_counts[&w[k].id] > 1
            })
            .collect();
        segments.extend(cuts.windows(2).map(|c| (i, c[0], c[1])));
    }
    let seg_key = |&(i, a, b): &(usize, usize, usize)| ids(&ways[i][a..=b]);
    let mut passes: FxHashMap<u64, usize> = FxHashMap::default();
    let mut distinct: FxHashMap<Vec<u64>, (usize, usize, usize)> = FxHashMap::default();
    let mut listed_segs: FxHashMap<Vec<u64>, usize> = FxHashMap::default();
    for seg in &segments {
        let (i, a, b) = *seg;
        *passes.entry(ways[i][a].id).or_insert(0) += 1;
        *passes.entry(ways[i][b].id).or_insert(0) += 1;
        let key = seg_key(seg);
        *listed_segs.entry(key.clone()).or_insert(0) += 1;
        distinct.entry(key).or_insert(*seg);
    }
    let mut distinct: Vec<(usize, usize, usize)> = distinct.into_values().collect();
    distinct.sort_unstable();
    type Seg = (usize, usize, usize);
    let seg_length_calc = |&(i, a, b): &Seg| -> f64 {
        ways[i][a..=b]
            .windows(2)
            .map(|w| dist_haversine(&w[0], &w[1]))
            .sum()
    };
    let distinct_lengths: Vec<f64> = distinct.iter().map(seg_length_calc).collect();
    let distinct_listed: Vec<usize> = distinct.iter().map(|s| listed_segs[&seg_key(s)]).collect();
    // Map junction node IDs to dense indices 0..num_nodes for fast, allocation-free DFS.
    let mut node_to_idx: FxHashMap<u64, usize> = FxHashMap::default();
    let mut idx_to_node: Vec<u64> = Vec::new();
    let mut intern = |id: u64| -> usize {
        *node_to_idx.entry(id).or_insert_with(|| {
            let idx = idx_to_node.len();
            idx_to_node.push(id);
            idx
        })
    };
    let mut distinct_ends: Vec<(usize, usize)> = Vec::with_capacity(distinct.len());
    let mut at_idx: Vec<Vec<(usize, usize)>> = Vec::new();
    for (s_idx, &(i, a, b)) in distinct.iter().enumerate() {
        let ua = intern(ways[i][a].id);
        let ub = intern(ways[i][b].id);
        let needed = ua.max(ub) + 1;
        if at_idx.len() < needed {
            at_idx.resize_with(needed, Vec::new);
        }
        distinct_ends.push((ua, ub));
        at_idx[ua].push((s_idx, ub));
        at_idx[ub].push((s_idx, ua));
    }
    let num_nodes = idx_to_node.len();
    let num_segs = distinct.len();
    let node_is_odd_leaf: Vec<bool> = (0..num_nodes)
        .map(|ni| at_idx[ni].len() == 1 && passes[&idx_to_node[ni]] % 2 == 1)
        .collect();
    // Reusable generation counters for `side` DFS (zero HashSet/Vec allocations per call).
    let mut node_mark: Vec<u32> = vec![0; num_nodes];
    let mut seg_mark: Vec<u32> = vec![0; num_segs];
    let mut path_mark: Vec<u32> = vec![0; num_segs];
    let mut mark_gen: u32 = 0;
    let mut dfs_stack: Vec<usize> = Vec::new();
    let mut side = |start: usize,
                    stop_at: Option<usize>,
                    path_indices: &[usize]|
     -> Option<(Vec<u64>, f64, usize)> {
        mark_gen = mark_gen.wrapping_add(1);
        if mark_gen == 0 {
            node_mark.fill(0);
            seg_mark.fill(0);
            path_mark.fill(0);
            mark_gen = 1;
        }
        let g = mark_gen;
        for &si in path_indices {
            path_mark[si] = g;
        }
        node_mark[start] = g;
        dfs_stack.clear();
        dfs_stack.push(start);
        let mut nodes = vec![idx_to_node[start]];
        let mut total_len = 0.0;
        let mut odd_leaves = usize::from(node_is_odd_leaf[start]);
        while let Some(node) = dfs_stack.pop() {
            for &(s_idx, next) in &at_idx[node] {
                if path_mark[s_idx] == g || seg_mark[s_idx] == g {
                    continue;
                }
                seg_mark[s_idx] = g;
                total_len += distinct_lengths[s_idx];
                if node_mark[next] != g {
                    if stop_at == Some(next) {
                        return None;
                    }
                    node_mark[next] = g;
                    nodes.push(idx_to_node[next]);
                    if node_is_odd_leaf[next] {
                        odd_leaves += 1;
                    }
                    dfs_stack.push(next);
                }
            }
        }
        Some((nodes, total_len, odd_leaves))
    };
    // chains of segments listed once, through nodes on no other segment, that are
    // the only way to a dead end (a street the route ends in) or to a part of the
    // route with no dead end (a loop at the end of a stem): spurs to turn around
    let mut spurs: Vec<(u64, u64, Vec<Seg>, bool)> = Vec::new();
    // the first and last ways listed are where the route starts and ends: a spur
    // with one of them on it, or past its dead end in a turnaround listed there
    // and back, is an end of the route
    let route_end = |dead: &[u64], path: &[Seg]| {
        let last = ways.len() - 1;
        if path.iter().any(|s| s.0 == 0 || s.0 == last) {
            return true;
        }
        let dead_set: FxHashSet<u64> = dead.iter().copied().collect();
        [&ways[0], &ways[last]]
            .iter()
            .any(|w| listed[&ids(w)] > 1 && w.iter().any(|m| dead_set.contains(&m.id)))
    };
    let mut chained: Vec<bool> = vec![false; num_segs];
    for s_idx in 0..num_segs {
        let seg = distinct[s_idx];
        let (i, a, b) = seg;
        if chained[s_idx] || distinct_listed[s_idx] > 1 || ways[i][a] == ways[i][b] {
            continue;
        }
        let mut path_idx = vec![s_idx];
        let mut ends = [distinct_ends[s_idx].0, distinct_ends[s_idx].1];
        for end in 0..2 {
            while at_idx[ends[end]].len() == 2 {
                let next = match at_idx[ends[end]]
                    .iter()
                    .find(|&&(si, _)| !path_idx.contains(&si))
                {
                    Some(&(next_si, next_node)) if distinct_listed[next_si] == 1 => {
                        (next_si, next_node)
                    }
                    _ => break,
                };
                ends[end] = next.1;
                if end == 0 {
                    path_idx.insert(0, next.0);
                } else {
                    path_idx.push(next.0);
                }
            }
        }
        for &si in &path_idx {
            chained[si] = true;
        }
        let [u, v] = ends;
        if u == v {
            continue;
        }
        let Some((side_u, length_u, leaves_u)) = side(u, Some(v), &path_idx) else {
            continue;
        };
        let (side_v, length_v, leaves_v) = side(v, None, &path_idx).unwrap();
        let dead_u = leaves_u == 0 || (side_u.len() == 1 && leaves_u == 1);
        let dead_v = leaves_v == 0 || (side_v.len() == 1 && leaves_v == 1);
        if side_u.len() == 1 && side_v.len() == 1 {
            continue;
        }
        let mut path: Vec<Seg> = path_idx.iter().map(|&si| distinct[si]).collect();
        if dead_u && (!dead_v || length_u <= length_v) {
            let end = route_end(&side_u, &path);
            spurs.push((idx_to_node[u], idx_to_node[v], path, end));
        } else if dead_v {
            path.reverse();
            let end = route_end(&side_v, &path);
            spurs.push((idx_to_node[v], idx_to_node[u], path, end));
        }
    }
    let mut odd_all: Vec<u64> = passes
        .iter()
        .filter(|(_, &p)| p % 2 == 1)
        .map(|(&id, _)| id)
        .collect();
    for (leaf, junction, _, _) in &spurs {
        for id in [leaf, junction] {
            match odd_all.iter().position(|o| o == id) {
                Some(p) => {
                    odd_all.remove(p);
                }
                None => odd_all.push(*id),
            }
        }
    }
    let odd_count = |kept: &[usize]| {
        let mut odd = odd_all.clone();
        for &k in kept {
            for id in [spurs[k].0, spurs[k].1] {
                match odd.iter().position(|o| *o == id) {
                    Some(p) => {
                        odd.remove(p);
                    }
                    None => odd.push(id),
                }
            }
        }
        odd.len()
    };
    let n = spurs.len();
    let spur_length = |k: usize| -> f64 {
        spurs[k]
            .2
            .iter()
            .flat_map(|&(i, a, b)| ways[i][a..=b].windows(2))
            .map(|w| dist_haversine(&w[0], &w[1]))
            .sum()
    };
    let lengths: Vec<f64> = (0..n).map(spur_length).collect();
    let one_way = |k: usize| {
        let mut steps = spurs[k]
            .2
            .iter()
            .flat_map(|&(i, a, b)| ways[i][a..=b].windows(2));
        steps.any(|w| oneway.contains(&(w[0].id, w[1].id)) || oneway.contains(&(w[1].id, w[0].id)))
    };
    // drive back as little as possible: keep the longest spurs as the ends
    let mut kept_sets: Vec<(f64, Vec<usize>)> = std::iter::once(vec![])
        .chain((0..n).map(|a| vec![a]))
        .chain((0..n).flat_map(|a| (a + 1..n).map(move |b| vec![a, b])))
        .filter(|kept| n > 0 && odd_count(kept) <= 2)
        .filter(|kept| (0..n).all(|k| kept.contains(&k) || !(spurs[k].3 || one_way(k))))
        .map(|kept| {
            let turned = (0..n)
                .filter(|k| !kept.contains(k))
                .map(|k| lengths[k])
                .sum();
            (turned, kept)
        })
        .collect();
    // driving back over more than that share of the route is more likely extra ways
    let route_length: f64 = distinct_lengths.iter().sum();
    kept_sets.retain(|(turned, _)| *turned <= route_length * max_length_share);
    kept_sets.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut rewrites = Vec::new();
    for (_, kept) in kept_sets {
        let turned: Vec<usize> = (0..n).filter(|k| !kept.contains(k)).collect();
        let mut dropped: Vec<(usize, usize, usize)> = Vec::new();
        let mut loops = Vec::new();
        let mut driven_back = Vec::new();
        for &k in &turned {
            let (leaf, junction, path, _) = &spurs[k];
            // nodes from the dead end to the junction, then back
            let mut out: Vec<Node> = Vec::new();
            let mut node = *leaf;
            for &(i, a, b) in path {
                let mut seg = ways[i][a..=b].to_vec();
                if seg[0].id != node {
                    seg.reverse();
                }
                node = seg[seg.len() - 1].id;
                out.extend(
                    if out.is_empty() { &seg[..] } else { &seg[1..] }
                        .iter()
                        .cloned(),
                );
                dropped.push((i, a, b));
            }
            let mut ring: Vec<Node> = out.iter().rev().cloned().collect();
            ring.extend_from_slice(&out[1..]);
            loops.push((*path.iter().min().unwrap(), *junction, ring));
            driven_back.push((out, lengths[k]));
        }
        // spurs from one junction are driven one after the other, in listed order
        loops.sort_by_key(|l| l.0);
        let mut merged: Vec<(Seg, u64, Vec<Node>)> = Vec::new();
        for (key, junction, ring) in loops {
            match merged.iter_mut().find(|m| m.1 == junction) {
                Some(m) => m.2.extend_from_slice(&ring[1..]),
                None => merged.push((key, junction, ring)),
            }
        }
        let mut rewritten: Vec<Vec<Node>> = Vec::new();
        for (i, w) in ways.iter().enumerate() {
            if w.len() < 2 {
                rewritten.push(w.clone());
                continue;
            }
            let mut part: Vec<Node> = Vec::new();
            for &(_, a, b) in segments.iter().filter(|s| s.0 == i) {
                if dropped.contains(&(i, a, b)) {
                    if part.len() > 1 {
                        rewritten.push(std::mem::take(&mut part));
                    }
                    part.clear();
                    // in the place of the spur's first way, to keep the listed order
                    if let Some((_, _, ring)) = merged.iter().find(|l| l.0 == (i, a, b)) {
                        rewritten.push(ring.clone());
                    }
                } else {
                    let from = if part.is_empty() { a } else { a + 1 };
                    part.extend_from_slice(&w[from..=b]);
                }
            }
            if part.len() > 1 {
                rewritten.push(part);
            }
        }
        if rewritten.is_empty() {
            continue;
        }
        rewrites.push(SpursDrivenBack {
            ways: rewritten,
            spurs: driven_back,
        });
    }
    rewrites
}

/// close every linestring in `f_ways` when `closed` is requested and the flatten
/// did not already fail, propagating a Broken status if any of them cannot be closed
fn close_if_needed(
    f_ways: Vec<Vec<Node>>,
    f_status: ParseStatus,
    tolerance: f64,
    closed: bool,
) -> (Vec<Vec<Node>>, ParseStatus) {
    if !closed || f_status == ParseStatus::Broken {
        return (f_ways, f_status);
    }
    let mut f_ways_closed = Vec::new();
    let mut f_status_closed = f_status;
    for w in f_ways {
        let (w_closed, w_status) = close_linestring(&w, tolerance);
        // union the workarounds so the flatten status (Sorted/Joined/...) is not
        // overwritten by the closing status; Broken stays absorbing
        f_status_closed = f_status_closed.combine(w_status);
        f_ways_closed.push(w_closed);
    }
    (f_ways_closed, f_status_closed)
}

/// assert closedness of a linestring within a tolerance
/// if it is not closed but in tolerance, close it
fn close_linestring(way: &Vec<Node>, tolerance: f64) -> (Vec<Node>, ParseStatus) {
    let mut closed = way.to_owned();
    let mut closed_status = ParseStatus::Ok;
    if closed[0] == closed[closed.len() - 1] {
        return (closed, closed_status);
    }
    if dist_haversine(&closed[0], &closed[closed.len() - 1]) <= tolerance {
        closed.push(closed[0].clone());
        closed_status = ParseStatus::Joined;
        return (closed, closed_status);
    }
    (Vec::new(), ParseStatus::Broken)
}

/// whether `ring` is closed (first node == last node)
fn is_closed(ring: &[Node]) -> bool {
    ring.len() > 1 && ring[0] == ring[ring.len() - 1]
}

/// position in `remaining` of the first open way that shares a node id with `end`
fn touching(end: &Node, remaining: &[Vec<Node>]) -> Option<usize> {
    remaining
        .iter()
        .position(|w| !is_closed(w) && (w[0] == *end || w[w.len() - 1] == *end))
}

/// (position in `remaining`, distance) of the open way whose endpoint is nearest to `end`
fn nearest(end: &Node, remaining: &[Vec<Node>]) -> Option<(usize, f64)> {
    remaining
        .iter()
        .enumerate()
        .filter(|(_, w)| !is_closed(w))
        .map(|(pos, w)| {
            let d = dist_haversine(end, &w[0]).min(dist_haversine(end, &w[w.len() - 1]));
            (pos, d)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// append `way` to the end of `ring`, reversing it so its nearest endpoint comes first;
/// the shared node is not repeated when the two touch exactly
fn attach(ring: &mut Vec<Node>, mut way: Vec<Node>) {
    let last = &ring[ring.len() - 1];
    if dist_haversine(last, &way[way.len() - 1]) < dist_haversine(last, &way[0]) {
        way.reverse();
    }
    let skip = if way[0] == *last { 1 } else { 0 };
    ring.extend(way.into_iter().skip(skip));
}

/// Assemble closed rings out of ways, the way the osm multipolygon model expects:
/// ways are chained by shared end nodes regardless of their member order, closed
/// ways are rings on their own. When a chain cannot be continued exactly, the
/// nearest endpoint within `tolerance` meters is used (`Joined`); taking a way
/// out of member order is reported as `Sorted`. Any ring that cannot be closed
/// makes the whole result `Broken` (empty).
fn assemble_rings(ways: &[Vec<Node>], tolerance: f64) -> (Vec<Vec<Node>>, ParseStatus) {
    let mut remaining: Vec<Vec<Node>> = ways.iter().filter(|w| !w.is_empty()).cloned().collect();
    if remaining.is_empty() {
        return (Vec::new(), ParseStatus::Broken);
    }
    let mut rings = Vec::new();
    let mut status = ParseStatus::Ok;
    while !remaining.is_empty() {
        let mut ring = remaining.remove(0);
        loop {
            if is_closed(&ring) {
                break;
            }
            if let Some(pos) = touching(&ring[ring.len() - 1], &remaining) {
                if pos != 0 {
                    status = status.combine(ParseStatus::Sorted);
                }
                attach(&mut ring, remaining.remove(pos));
                continue;
            }
            if touching(&ring[0], &remaining).is_some() {
                ring.reverse();
                continue;
            }
            // no exact continuation: bridge the smallest gap within tolerance,
            // either to another way or by closing the ring on itself
            let at_end = nearest(&ring[ring.len() - 1], &remaining);
            let at_start = nearest(&ring[0], &remaining);
            let close_gap = dist_haversine(&ring[0], &ring[ring.len() - 1]);
            let best_way = match (at_end, at_start) {
                (Some(e), Some(s)) if s.1 < e.1 => Some((s, true)),
                (Some(e), _) => Some((e, false)),
                (None, Some(s)) => Some((s, true)),
                (None, None) => None,
            };
            match best_way {
                Some(((pos, d), reverse_ring)) if d <= tolerance && d <= close_gap => {
                    if reverse_ring {
                        ring.reverse();
                    }
                    attach(&mut ring, remaining.remove(pos));
                    status = status.combine(ParseStatus::Joined);
                }
                _ if close_gap <= tolerance => {
                    ring.push(ring[0].clone());
                    status = status.combine(ParseStatus::Joined);
                }
                _ => return (Vec::new(), ParseStatus::Broken),
            }
        }
        // a closed ring needs at least 3 distinct nodes to enclose anything
        if ring.len() < 4 {
            return (Vec::new(), ParseStatus::Broken);
        }
        rings.push(ring);
    }
    (rings, status)
}

/// even-odd (ray casting) point in closed ring test on plain lon/lat
fn point_in_ring(p: &Node, ring: &[Node]) -> bool {
    let mut inside = false;
    for i in 1..ring.len() {
        let (a, b) = (&ring[i - 1], &ring[i]);
        if (a.lat > p.lat) != (b.lat > p.lat) {
            let lon = a.lon + (p.lat - a.lat) / (b.lat - a.lat) * (b.lon - a.lon);
            if p.lon < lon {
                inside = !inside;
            }
        }
    }
    inside
}

/// bounding box area of a ring, used to pick the innermost of nested outer rings
fn bbox_area(ring: &[Node]) -> f64 {
    let (mut minx, mut miny, mut maxx, mut maxy) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for n in ring {
        minx = minx.min(n.lon);
        maxx = maxx.max(n.lon);
        miny = miny.min(n.lat);
        maxy = maxy.max(n.lat);
    }
    (maxx - minx) * (maxy - miny)
}

/// group rings into polygons: one per outer ring, each inner ring goes to the
/// smallest outer ring that contains its first node (inner rings that fall in no
/// outer ring are dropped)
fn build_polygons(outers: Vec<Vec<Node>>, inners: Vec<Vec<Node>>) -> Vec<Vec<Vec<Node>>> {
    let areas: Vec<f64> = outers.iter().map(|o| bbox_area(o)).collect();
    let mut polygons: Vec<Vec<Vec<Node>>> = outers.into_iter().map(|o| vec![o]).collect();
    for inner in inners {
        let container = polygons
            .iter()
            .enumerate()
            .filter(|(_, p)| point_in_ring(&inner[0], &p[0]))
            .min_by(|a, b| areas[a.0].total_cmp(&areas[b.0]))
            .map(|(i, _)| i);
        if let Some(i) = container {
            polygons[i].push(inner);
        }
    }
    polygons
}

/// assemble a multipolygon out of `outer` and `inner` ways (see `assemble_rings`);
/// a broken ring on either side makes the whole area `Broken`
fn polygons_from_ways(
    outer: &[Vec<Node>],
    inner: &[Vec<Node>],
    tolerance: f64,
) -> (Vec<Vec<Vec<Node>>>, ParseStatus) {
    let (outer_rings, outer_status) = assemble_rings(outer, tolerance);
    if outer_status == ParseStatus::Broken {
        return (Vec::new(), ParseStatus::Broken);
    }
    let (inner_rings, inner_status) = if inner.is_empty() {
        (Vec::new(), ParseStatus::Ok)
    } else {
        assemble_rings(inner, tolerance)
    };
    if inner_status == ParseStatus::Broken {
        return (Vec::new(), ParseStatus::Broken);
    }
    (
        build_polygons(outer_rings, inner_rings),
        outer_status.combine(inner_status),
    )
}

impl Relation {
    /// best effort multipolygon from the ways of this (multipolygon / boundary) relation:
    /// ways with role `inner` are holes, every other way is part of an outer ring; rings
    /// are chained by shared nodes in any member order and gaps up to `tolerance` meters
    /// are bridged. Returns one polygon (outer ring + its holes) per outer ring.
    pub fn polygons(&self, tolerance: f64) -> (Vec<Vec<Vec<Node>>>, ParseStatus) {
        let (inner, outer): (Vec<&Way>, Vec<&Way>) = self
            .ways
            .iter()
            .filter(|w| !w.nodes.is_empty())
            .partition(|w| w.role == "inner");
        let nodes = |ways: Vec<&Way>| {
            ways.into_iter()
                .map(|w| w.nodes.clone())
                .collect::<Vec<_>>()
        };
        polygons_from_ways(&nodes(outer), &nodes(inner), tolerance)
    }
}

impl Way {
    /// best effort polygon from a closed (or closeable within `tolerance` meters) way
    pub fn polygons(&self, tolerance: f64) -> (Vec<Vec<Vec<Node>>>, ParseStatus) {
        polygons_from_ways(std::slice::from_ref(&self.nodes), &[], tolerance)
    }
}

/// whether a way with this relation member role is part of the route itinerary:
/// PTv2 route ways carry no role, PTv1 used `forward`/`backward`, and
/// `hail_and_ride` marks a stretch of the itinerary; `platform*`/`stop*` way members
/// (platform areas or lines beside the road, stop ways) are not travelled
/// `route=*` values that run on rails, where `oneway` is not looked at
pub(super) const RAIL_ROUTES: [&str; 8] = [
    "tram",
    "train",
    "light_rail",
    "subway",
    "monorail",
    "railway",
    "funicular",
    "narrow_gauge",
];

pub fn is_itinerary_role(role: &str) -> bool {
    matches!(role, "" | "forward" | "backward" | "hail_and_ride")
}

impl Relation {
    /// best effort get a linestring or multilinestring from the itinerary ways of this relation
    /// (see [`is_itinerary_role`]; `platform*` and `stop*` way members are kept in `ways`
    /// but not travelled)
    /// if `tolerance` is > 0, then it also join gaps in the ways into one linestring when possible
    /// `tolerance` is in meters
    /// param `closed` to assert that the linestring last first element is within tolerance to the first element
    pub fn flatten_ways(&self, tolerance: f64, closed: bool) -> (Vec<Vec<Node>>, ParseStatus) {
        // skip degenerate (empty) ways: on a clipped extract a way's nodes can
        // all fall outside the downloaded area, and an empty way would panic the
        // index-based joining in flatten_ways
        let ways: Vec<Vec<Node>> = self
            .ways
            .iter()
            .filter(|w| is_itinerary_role(&w.role))
            .map(|w| w.nodes.clone())
            .filter(|nodes| !nodes.is_empty())
            .collect();
        let oneway = self.oneway_steps();
        let (mut f_ways, f_status) = flatten_ways_oneway(&ways, tolerance, &oneway);
        orient_by_oneway(&mut f_ways, &oneway);

        // check and close if needed
        close_if_needed(f_ways, f_status, tolerance, closed)
    }

    /// the itinerary ways of this relation that have nodes, in member order
    /// (see [`is_itinerary_role`])
    pub fn itinerary_ways(&self) -> Vec<&Way> {
        // skip degenerate (empty) ways, see `flatten_ways`
        self.ways
            .iter()
            .filter(|w| is_itinerary_role(&w.role) && !w.nodes.is_empty())
            .collect()
    }

    /// best effort get a linestring from the itinerary ways of this relation, using only
    /// the `workarounds` that are on, and the report of the ones that were needed
    pub fn convert(&self, workarounds: &Workarounds) -> (Vec<Vec<Node>>, Report) {
        let (ways, _, report) = self.convert_with_order(workarounds);
        (ways, report)
    }

    /// like [`Relation::convert`], also returning the itinerary way ids in the order
    /// they were walked to build the linestring
    pub(super) fn convert_with_order(
        &self,
        workarounds: &Workarounds,
    ) -> (Vec<Vec<Node>>, Vec<u64>, Report) {
        let itinerary = self.itinerary_ways();
        let ways: Vec<Vec<Node>> = itinerary.iter().map(|w| w.nodes.clone()).collect();
        let oneway = self.oneway_steps();
        let mut line = convert_ways(&ways, workarounds, &oneway);
        orient_by_oneway(&mut line.ways, &oneway);
        anchor_closed_loop(&mut line.ways, &itinerary, &self.stops);
        let way_order = reconstruct_way_order(&itinerary, &line.ways);
        let report = converter::report(&itinerary, &line, workarounds);
        (line.ways, way_order, report)
    }

    /// whether `oneway` is looked at on the ways of this route: not on rail routes
    pub(super) fn follows_oneways(&self) -> bool {
        let route = self.tags.get("route").map(String::as_str).unwrap_or("");
        !RAIL_ROUTES.contains(&route)
    }

    /// the steps (from node id, to node id) the one-way itinerary ways allow.
    /// None for rail routes, where `oneway` is not looked at, like in the fixer
    fn oneway_steps(&self) -> HashSet<(u64, u64)> {
        let mut legal = HashSet::new();
        if !self.follows_oneways() {
            return legal;
        }
        for way in self.ways.iter().filter(|w| is_itinerary_role(&w.role)) {
            let Some((forward, _)) = way.oneway() else {
                continue;
            };
            for w in way.nodes.windows(2) {
                if forward {
                    legal.insert((w[0].id, w[1].id));
                } else {
                    legal.insert((w[1].id, w[0].id));
                }
            }
        }
        legal
    }
}

impl Way {
    /// the direction a public transport vehicle has to travel this way in, when it is
    /// one-way for it: whether it is the direction of its nodes, and the value that says so
    pub(super) fn oneway(&self) -> Option<(bool, &str)> {
        let way = self;
        let tag = |k: &str| way.tags.get(k).map(String::as_str);
        let roundabout = matches!(tag("junction"), Some("roundabout" | "circular"));
        let oneway = tag("oneway:bus")
            .or(tag("oneway:psv"))
            .or(tag("oneway"))
            .unwrap_or(if roundabout { "yes" } else { "no" });
        let forward = match oneway {
            "yes" | "true" | "1" => true,
            "-1" | "reverse" => false,
            _ => return None,
        };
        // a contraflow bus lane lets the bus travel a one-way street both ways
        let back = if forward { "backward" } else { "forward" };
        let allowed = |k: String| matches!(tag(&k), Some("yes" | "designated"));
        let lane = |k: String| tag(&k).is_some_and(|v| v != "0");
        let contraflow = way
            .tags
            .iter()
            .any(|(k, v)| k.starts_with("busway") && v.starts_with("opposite"))
            || ["bus", "psv"]
                .iter()
                .any(|m| allowed(format!("{m}:{back}")) || lane(format!("lanes:{m}:{back}")));
        if contraflow && tag("oneway:bus").or(tag("oneway:psv")).is_none() {
            return None;
        }
        Some((forward, oneway))
    }
}

/// reverse the flattened line when more of its one-way length is travelled
/// against the `legal` steps of its one-way ways than along them: the sorts keep
/// the listed direction, or pick one arbitrarily, and the streets tell which way
/// the vehicle really goes
fn orient_by_oneway(f_ways: &mut Vec<Vec<Node>>, legal: &HashSet<(u64, u64)>) {
    let (along, against) = oneway_lengths(f_ways, legal);
    if against > along {
        f_ways.reverse();
        f_ways.iter_mut().for_each(|line| line.reverse());
    }
}

/// the one-way length of `f_ways` travelled along the `legal` steps, and against them
fn oneway_lengths(f_ways: &[Vec<Node>], legal: &HashSet<(u64, u64)>) -> (f64, f64) {
    let (mut along, mut against) = (0.0, 0.0);
    for w in f_ways.iter().flat_map(|line| line.windows(2)) {
        if legal.contains(&(w[0].id, w[1].id)) {
            along += dist_haversine(&w[0], &w[1]);
        } else if legal.contains(&(w[1].id, w[0].id)) {
            against += dist_haversine(&w[0], &w[1]);
        }
    }
    (along, against)
}

/// When the flattened route is a single closed loop, rotate it so it starts at the
/// way boundary closest to the first stop (or, if there are no stops, the original
/// first itinerary way's start node). This prevents loop routes from starting at an
/// arbitrary roundabout or splice point mid-route.
fn anchor_closed_loop(f_ways: &mut [Vec<Node>], itinerary: &[&Way], stops: &[Node]) {
    if f_ways.len() != 1 {
        return;
    }
    let ring = &mut f_ways[0];
    if ring.len() < 3 {
        return;
    }
    fn matches_closed_way_cycle(slice: &[Node], way_nodes: &[Node]) -> bool {
        let len = way_nodes.len();
        if slice.len() != len || len < 3 || slice[0].id != slice[len - 1].id {
            return false;
        }
        let n = len - 1;
        (0..n).any(|off| {
            (0..n).all(|j| slice[j].id == way_nodes[(off + j) % n].id)
                || (0..n).all(|j| slice[j].id == way_nodes[(off + n - j) % n].id)
        })
    }

    let exact_closed = ring.first().map(|n| n.id) == ring.last().map(|n| n.id);
    // Also treat the route as a closed loop when a closed itinerary way (e.g. an unsplit
    // roundabout) was spliced at the head or tail of `ring` and contains the opposite end,
    // trimming the redundant wrap past that node so `ring` becomes exact-closed without
    // inventing any closing segment.
    if !exact_closed {
        let first_id = ring[0].id;
        let last_id = ring[ring.len() - 1].id;
        let mut trimmed: Option<(usize, usize)> = None;
        for w in itinerary {
            let wlen = w.nodes.len();
            if wlen < 3
                || ring.len() <= wlen
                || w.nodes.first().map(|n| n.id) != w.nodes.last().map(|n| n.id)
            {
                continue;
            }
            let tail_start = ring.len() - wlen;
            if matches_closed_way_cycle(&ring[tail_start..], &w.nodes) {
                if let Some(off) = ring[tail_start..].iter().position(|n| n.id == first_id) {
                    trimmed = Some((0, tail_start + off));
                    break;
                }
            }
            if matches_closed_way_cycle(&ring[..wlen], &w.nodes) {
                if let Some(off) = ring[..wlen].iter().rposition(|n| n.id == last_id) {
                    trimmed = Some((off, ring.len() - 1));
                    break;
                }
            }
        }
        let Some((lo, hi)) = trimmed else {
            return;
        };
        *ring = ring[lo..=hi].to_vec();
    }
    let m = ring.len() - 1;
    let anchor = stops
        .first()
        .or_else(|| itinerary.first().and_then(|w| w.nodes.first()));
    let Some(anchor) = anchor else {
        return;
    };
    let mut boundary_ids = HashSet::new();
    for w in itinerary {
        if let Some(first) = w.nodes.first() {
            boundary_ids.insert(first.id);
        }
        if let Some(last) = w.nodes.last() {
            boundary_ids.insert(last.id);
        }
    }
    // Find the node ID on the loop closest to the anchor (exact node ID match wins immediately)
    let best_i = (0..m)
        .find(|&i| ring[i].id == anchor.id)
        .or_else(|| {
            (0..m).min_by(|&a, &b| {
                dist_haversine(&ring[a], anchor)
                    .partial_cmp(&dist_haversine(&ring[b], anchor))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        })
        .unwrap_or(0);
    let best_node_id = ring[best_i].id;

    // Collect every visit to best_node_id on the ring (a figure-8 visits the terminus twice),
    // walk each backward to its way-boundary start, and pick the candidate that matches the
    // longest prefix of the original itinerary ways.
    let mut candidates: Vec<usize> = Vec::new();
    for i in 0..m {
        if ring[i].id != best_node_id {
            continue;
        }
        let mut s = i;
        if !boundary_ids.is_empty() {
            for step in 0..m {
                let idx = (i + m - step) % m;
                if boundary_ids.contains(&ring[idx].id) {
                    s = idx;
                    break;
                }
            }
        }
        if !candidates.contains(&s) {
            candidates.push(s);
        }
    }
    let start = if candidates.len() <= 1 {
        candidates.first().copied().unwrap_or(0)
    } else {
        candidates
            .into_iter()
            .enumerate()
            .max_by_key(|&(ord, cand)| {
                let mut pos = 0usize;
                let mut matched = 0usize;
                for w in itinerary {
                    let wlen = w.nodes.len();
                    if wlen < 2 || pos + wlen > m + 1 {
                        break;
                    }
                    let is_closed = wlen >= 3 && w.nodes[0].id == w.nodes[wlen - 1].id;
                    let fwd = w
                        .nodes
                        .iter()
                        .enumerate()
                        .all(|(j, n)| ring[(cand + pos + j) % m].id == n.id);
                    let bwd = !fwd
                        && w.nodes
                            .iter()
                            .rev()
                            .enumerate()
                            .all(|(j, n)| ring[(cand + pos + j) % m].id == n.id);
                    let rot_closed = !fwd
                        && !bwd
                        && is_closed
                        && (0..wlen - 1).any(|off| {
                            let n = wlen - 1;
                            (0..wlen)
                                .all(|j| ring[(cand + pos + j) % m].id == w.nodes[(off + j) % n].id)
                                || (0..wlen).all(|j| {
                                    ring[(cand + pos + j) % m].id
                                        == w.nodes[(off + n - (j % n)) % n].id
                                })
                        });
                    if fwd || bwd || rot_closed {
                        matched += 1;
                        pos += wlen - 1;
                    } else {
                        break;
                    }
                }
                (matched, std::cmp::Reverse(ord))
            })
            .map(|(_, cand)| cand)
            .unwrap_or(0)
    };
    if start == 0 {
        return;
    }
    let mut rotated = Vec::with_capacity(m + 1);
    rotated.extend_from_slice(&ring[start..m]);
    rotated.extend_from_slice(&ring[..=start]);
    *ring = rotated;
}

/// Reconstruct the ordered itinerary way IDs walked by `line_ways`.
/// Matches whole ways forward or backward along each piece, skipping synthetic gap
/// bridge edges and handling partial closed-way traversals (e.g. roundabouts).
fn reconstruct_way_order(itinerary: &[&Way], line_ways: &[Vec<Node>]) -> Vec<u64> {
    if itinerary.is_empty() || line_ways.is_empty() {
        return Vec::new();
    }
    let mut used = vec![false; itinerary.len()];
    let mut order = Vec::new();

    for piece in line_ways {
        if piece.len() < 2 {
            continue;
        }
        let mut pos = 0;
        while pos + 1 < piece.len() {
            // Prefer an unused full way match; break ties by longest node sequence
            let mut best: Option<(usize, usize, bool)> = None; // (idx, step, already_used)
            for (idx, w) in itinerary.iter().enumerate() {
                let wlen = w.nodes.len();
                if wlen < 2 || pos + wlen > piece.len() {
                    continue;
                }
                let fwd = w
                    .nodes
                    .iter()
                    .enumerate()
                    .all(|(j, n)| piece[pos + j].id == n.id);
                let bwd = !fwd
                    && w.nodes
                        .iter()
                        .rev()
                        .enumerate()
                        .all(|(j, n)| piece[pos + j].id == n.id);
                if fwd || bwd {
                    let cand = (idx, wlen - 1, used[idx]);
                    let replace = match best {
                        None => true,
                        Some((_, b_step, b_used)) => {
                            (!cand.2 && b_used) || (cand.2 == b_used && cand.1 > b_step)
                        }
                    };
                    if replace {
                        best = Some(cand);
                    }
                }
            }
            if let Some((idx, step, _)) = best {
                used[idx] = true;
                order.push(itinerary[idx].id);
                pos += step;
                continue;
            }
            // Fallback for partial way traversal (e.g. part of a roundabout) or synthetic gap edge
            let (a, b) = (piece[pos].id, piece[pos + 1].id);
            let partial = itinerary.iter().enumerate().find(|(_, w)| {
                w.nodes
                    .windows(2)
                    .any(|e| (e[0].id == a && e[1].id == b) || (e[0].id == b && e[1].id == a))
            });
            if let Some((idx, w)) = partial {
                used[idx] = true;
                if order.last().copied() != Some(w.id) {
                    order.push(w.id);
                }
            }
            pos += 1;
        }
    }
    order
}

impl Way {
    /// best effort get a closed linestring from the nodes that compose this way
    /// if `tolerance` is > 0, then it also join gap in the way into one closed linestring when possible
    /// `tolerance` is in meters
    pub fn flatten_ways(&self, tolerance: f64, closed: bool) -> (Vec<Vec<Node>>, ParseStatus) {
        // skip a degenerate (empty) way: on a clipped extract the nodes can all
        // fall outside the downloaded area, which would panic the joining below
        let ways: Vec<Vec<Node>> = std::iter::once(self.nodes.clone())
            .filter(|nodes| !nodes.is_empty())
            .collect();
        let (f_ways, f_status) = flatten_ways(&ways, tolerance);

        // check and close if needed
        close_if_needed(f_ways, f_status, tolerance, closed)
    }
}

impl Area {
    pub fn to_geojson(&self) -> String {
        json!({
            "type": "Feature",
            "properties": {
                "id": self.id,
                "id_type": self.id_type,
                "tags": self.tags.as_ref(),
                "info": self.info.as_ref(),
                "parse_status": {
                    "code": self.parse_status.code(),
                    "detail": self.parse_status.detail(),
                }
            },
            "geometry": {
                "type": "MultiPolygon",
                "coordinates": self.geometry
            }
        })
        .to_string()
    }
}

impl Member {
    pub fn to_json_value(&self) -> serde_json::Value {
        json!({
            "type": self.osm_type.as_str(),
            "id": self.id,
            "role": self.role,
        })
    }
}

impl RouteMaster {
    pub fn to_json_value(&self) -> serde_json::Value {
        let mut obj = serde_json::Map::new();
        obj.insert("id".to_string(), json!(self.id));
        obj.insert("tags".to_string(), json!(self.tags.as_ref()));
        obj.insert("info".to_string(), json!(self.info.as_ref()));
        obj.insert(
            "members".to_string(),
            json!(self
                .members
                .iter()
                .map(Member::to_json_value)
                .collect::<Vec<_>>()),
        );
        if let Some(checker) = &self.checker {
            obj.insert("checker".to_string(), checker.to_json());
        }
        serde_json::Value::Object(obj)
    }
}

impl StopArea {
    pub fn to_json_value(&self) -> serde_json::Value {
        let mut obj = serde_json::Map::new();
        obj.insert("id".to_string(), json!(self.id));
        obj.insert("tags".to_string(), json!(self.tags.as_ref()));
        obj.insert("info".to_string(), json!(self.info.as_ref()));
        obj.insert(
            "members".to_string(),
            json!(self
                .members
                .iter()
                .map(Member::to_json_value)
                .collect::<Vec<_>>()),
        );
        obj.insert(
            "station_ids".to_string(),
            json!(self
                .station_ids
                .iter()
                .map(|(t, id)| json!({ "type": t.as_str(), "id": id }))
                .collect::<Vec<_>>()),
        );
        obj.insert(
            "stop_area_group_ids".to_string(),
            json!(self.stop_area_group_ids),
        );
        if let Some(checker) = &self.checker {
            obj.insert("checker".to_string(), checker.to_json());
        }
        serde_json::Value::Object(obj)
    }
}

impl Station {
    pub fn id_type(&self) -> char {
        match self.osm_type {
            OsmType::Node => 'n',
            OsmType::Way => 'w',
            OsmType::Relation => 'r',
        }
    }

    pub fn to_json_value(&self) -> serde_json::Value {
        let mut properties = serde_json::Map::new();
        properties.insert("id".to_string(), json!(self.id));
        properties.insert("id_type".to_string(), json!(self.id_type()));
        properties.insert("tags".to_string(), json!(self.tags.as_ref()));
        properties.insert("info".to_string(), json!(self.info.as_ref()));
        if let Some(checker) = &self.checker {
            properties.insert("checker".to_string(), checker.to_json());
        }
        let geometry = match &self.geometry {
            StationGeometry::Point((lon, lat)) => json!({
                "type": "Point",
                "coordinates": [lon, lat],
            }),
            StationGeometry::Polygon(rings) => json!({
                "type": "Polygon",
                "coordinates": rings,
            }),
            StationGeometry::MultiPolygon(polys) => json!({
                "type": "MultiPolygon",
                "coordinates": polys,
            }),
            StationGeometry::None => serde_json::Value::Null,
        };
        json!({
            "type": "Feature",
            "properties": properties,
            "geometry": geometry,
        })
    }
}

impl StopAreaGroup {
    pub fn to_json_value(&self) -> serde_json::Value {
        let mut obj = serde_json::Map::new();
        obj.insert("id".to_string(), json!(self.id));
        obj.insert("tags".to_string(), json!(self.tags.as_ref()));
        obj.insert("info".to_string(), json!(self.info.as_ref()));
        obj.insert(
            "members".to_string(),
            json!(self
                .members
                .iter()
                .map(Member::to_json_value)
                .collect::<Vec<_>>()),
        );
        if let Some(checker) = &self.checker {
            obj.insert("checker".to_string(), checker.to_json());
        }
        serde_json::Value::Object(obj)
    }
}

impl PublicTransport {
    pub fn to_json_value(&self) -> serde_json::Value {
        let mut properties = serde_json::Map::new();
        properties.insert("id".to_string(), json!(self.id));
        properties.insert("tags".to_string(), json!(self.tags.as_ref()));
        properties.insert("info".to_string(), json!(self.info.as_ref()));
        if let Some(checker) = &self.checker {
            properties.insert("checker".to_string(), checker.to_json());
        }
        if let Some(converter) = &self.converter {
            properties.insert("converter".to_string(), converter.to_json());
            properties.insert("way_order".to_string(), json!(self.way_order));
        }
        properties.insert("route_master_ids".to_string(), json!(self.route_master_ids));
        properties.insert("stop_area_ids".to_string(), json!(self.stop_area_ids));
        let geometry = match &self.converter {
            Some(_) => json!({
                "type": "LineString",
                "coordinates": self.geometry
            }),
            None => serde_json::Value::Null,
        };
        json!({
            "type": "FeatureCollection",
            "properties": properties,
            "features": [
                {
                    "type": "Feature",
                    "geometry": geometry
                },
                {
                    "type": "FeatureCollection",
                    "features": self.stops.iter().map(|s| json!({
                        "type": "Feature",
                        "properties": {
                            "id": s.id,
                            "role": s.role,
                            "tags": s.tags.as_ref(),
                        },
                        "geometry": {
                            "type": "Point",
                            "coordinates": [s.lon, s.lat]
                        }
                    })).collect::<Vec<_>>()
                },
            ]
        })
    }

    pub fn to_geojson(&self) -> String {
        self.to_json_value().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// build a bare node (equality only depends on `id`)
    fn n(id: u64, lat: f64, lon: f64) -> Node {
        Node {
            id,
            tags: Arc::new(HashMap::new()),
            lat,
            lon,
            role: String::new(),
        }
    }

    /// ids of the nodes in a single way, in order
    fn ids(way: &[Node]) -> Vec<u64> {
        way.iter().map(|node| node.id).collect()
    }

    /// id of the first node of each way
    fn first_ids(ways: &[Vec<Node>]) -> Vec<u64> {
        ways.iter().map(|w| w[0].id).collect()
    }

    const EPS: f64 = 1e-9;

    #[test]
    fn pointdistance_is_euclidean() {
        // 3-4-5 triangle in (lat, lon) space
        assert!((pointdistance(&n(1, 0.0, 0.0), &n(2, 3.0, 4.0)) - 5.0).abs() < EPS);
        assert!(pointdistance(&n(1, 0.0, 0.0), &n(2, 0.0, 0.0)).abs() < EPS);
    }

    #[test]
    fn dist_haversine_one_degree_of_latitude() {
        // one degree of latitude is ~111.19 km on a 6_371_000 m sphere
        let d = dist_haversine(&n(1, 0.0, 0.0), &n(2, 1.0, 0.0));
        assert!((d - 111_194.93).abs() < 1.0, "got {}", d);
        assert!(dist_haversine(&n(1, 0.0, 0.0), &n(2, 0.0, 0.0)).abs() < EPS);
    }

    #[test]
    fn edgedistance_returns_min_endpoint_distance() {
        // closest endpoints are (0,10)&(0,11) -> distance 1
        let w1 = vec![n(1, 0.0, 0.0), n(2, 0.0, 10.0)];
        let w2 = vec![n(3, 0.0, 11.0), n(4, 0.0, 20.0)];
        let d = edgedistance(&w1, &w2);
        assert!((d - 1.0).abs() < EPS, "got {}", d);
        // regression: seeded with -1.0 the fold always returned -1.0
        assert!(d > 0.0, "edgedistance must be a real distance, got {}", d);
    }

    #[test]
    fn first_pass_joins_a_forward_chain() {
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
        ];
        let out = first_pass(&ways);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 3]);
    }

    #[test]
    fn first_pass_reverses_the_second_segment() {
        // second way shares its *last* node with the chain, so it is reversed
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(3, 0.0, 2.0), n(2, 0.0, 1.0)],
        ];
        let out = first_pass(&ways);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 3]);
    }

    #[test]
    fn first_pass_reverses_the_first_segment() {
        // first way must be reversed so its end matches the second way's start
        let ways = vec![
            vec![n(2, 0.0, 1.0), n(1, 0.0, 0.0)],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
        ];
        let out = first_pass(&ways);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 3]);
    }

    #[test]
    fn first_pass_keeps_disconnected_ways_separate() {
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(3, 0.0, 5.0), n(4, 0.0, 6.0)],
        ];
        let out = first_pass(&ways);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn sort_ways_orders_by_proximity() {
        // way1 is closest to way0's end, so it must come before the far way2.
        // with the old edgedistance bug every distance was -1.0 and the input
        // order [0, 2, 1] was preserved instead.
        let way0 = vec![n(10, 0.0, 0.0), n(11, 0.0, 1.0)];
        let way1 = vec![n(20, 0.0, 1.5), n(21, 0.0, 2.0)];
        let way2 = vec![n(30, 0.0, 10.0), n(31, 0.0, 11.0)];
        let sorted = sort_ways(&vec![way0, way2, way1], 0);
        assert_eq!(first_ids(&sorted), vec![10, 20, 30]);
    }

    #[test]
    fn join_ways_bridges_a_gap_within_tolerance() {
        // ~11 m gap between the two ways
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001)],
            vec![n(3, 0.0, 0.0011), n(4, 0.0, 0.002)],
        ];
        let joined = join_ways(&ways, 50.0).0;
        assert_eq!(joined.len(), 1);
        assert_eq!(ids(&joined[0]), vec![1, 2, 3, 4]);
    }

    #[test]
    fn join_ways_reverses_a_segment_to_bridge_a_gap() {
        // second way is oriented backwards; its last node is the near one
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001)],
            vec![n(3, 0.0, 0.002), n(4, 0.0, 0.0011)],
        ];
        let joined = join_ways(&ways, 50.0).0;
        assert_eq!(joined.len(), 1);
        assert_eq!(ids(&joined[0]), vec![1, 2, 4, 3]);
    }

    #[test]
    fn join_ways_keeps_ways_apart_when_gap_exceeds_tolerance() {
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001)],
            vec![n(3, 0.0, 0.0011), n(4, 0.0, 0.002)],
        ];
        let joined = join_ways(&ways, 5.0).0;
        assert_eq!(joined.len(), 2);
    }

    #[test]
    fn join_ways_does_not_record_gap_or_duplicate_node_for_shared_endpoints() {
        // all four shared-endpoint orientations:
        // (1,2) + (2,3) -> [1,2,3]            (last_end == w_start)
        // + (4,3)       -> [1,2,3,4]          (last_end == w_end)
        // + (1,5)       -> [4,3,2,1,5]        (last_start == w_start)
        // + (6,4)       -> [5,1,2,3,4,6]      (last_start == w_end)
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001)],
            vec![n(2, 0.0, 0.001), n(3, 0.0, 0.002)],
            vec![n(4, 0.0, 0.003), n(3, 0.0, 0.002)],
            vec![n(1, 0.0, 0.0), n(5, 0.0, -0.001)],
            vec![n(6, 0.0, 0.004), n(4, 0.0, 0.003)],
        ];
        let (joined, gaps) = join_ways(&ways, 50.0);
        assert_eq!(joined.len(), 1);
        assert_eq!(ids(&joined[0]), vec![5, 1, 2, 3, 4, 6]);
        assert!(gaps.is_empty(), "expected no gaps, got {:?}", gaps);
    }

    #[test]
    fn join_ways_records_gap_for_distinct_nodes_at_same_coordinates() {
        // two different OSM nodes at the exact same coordinates are not connected
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001)],
            vec![n(99, 0.0, 0.001), n(3, 0.0, 0.002)],
        ];
        let (joined, gaps) = join_ways(&ways, 50.0);
        assert_eq!(joined.len(), 1);
        assert_eq!(ids(&joined[0]), vec![1, 2, 99, 3]);
        assert_eq!(gaps.len(), 1);
        assert_eq!((gaps[0].0.id, gaps[0].1.id), (2, 99));
    }

    #[test]
    fn sort_and_join_only_reports_real_gaps_when_sorted_pieces_share_a_node() {
        // pieces out of order: A=(1->2), C=(4->5), B=(2->3) with a ~11 m gap between 3 and 4.
        // After sorting: A, B, C — A and B share node 2, only B->C is a real gap.
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001)],
            vec![n(4, 0.0, 0.0021), n(5, 0.0, 0.003)],
            vec![n(2, 0.0, 0.001), n(3, 0.0, 0.002)],
        ];
        let line = sort_and_join(&ways, 50.0, &Workarounds::default());
        assert_eq!(line.status, ParseStatus::JoinedSorted);
        assert_eq!(ids(&line.ways[0]), vec![1, 2, 3, 4, 5]);
        assert_eq!(line.gaps.len(), 1);
        assert_eq!((line.gaps[0].0.id, line.gaps[0].1.id), (3, 4));
    }

    #[test]
    fn close_linestring_leaves_already_closed_ring_untouched() {
        let way = vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001), n(1, 0.0, 0.0)];
        let (closed, status) = close_linestring(&way, 50.0);
        assert_eq!(status, ParseStatus::Ok);
        assert_eq!(ids(&closed), vec![1, 2, 1]);
    }

    #[test]
    fn close_linestring_closes_a_ring_within_tolerance() {
        // last node is ~11 m from the first, closeable within 50 m
        let way = vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001), n(3, 0.0, 0.0001)];
        let (closed, status) = close_linestring(&way, 50.0);
        assert_eq!(status, ParseStatus::Joined);
        assert_eq!(closed.len(), 4);
        assert_eq!(closed[0], closed[closed.len() - 1]);
    }

    #[test]
    fn close_linestring_reports_broken_when_out_of_tolerance() {
        let way = vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)];
        let (closed, status) = close_linestring(&way, 50.0);
        assert_eq!(status, ParseStatus::Broken);
        assert!(closed.is_empty());
    }

    #[test]
    fn flatten_ways_empty_is_broken() {
        let (out, status) = flatten_ways(&Vec::new(), 50.0);
        assert_eq!(status, ParseStatus::Broken);
        assert!(out.is_empty());
    }

    #[test]
    fn flatten_ways_connected_chain_is_ok() {
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Ok);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 3]);
    }

    #[test]
    fn flatten_ways_bridges_small_gap_as_joined() {
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001)],
            vec![n(3, 0.0, 0.0011), n(4, 0.0, 0.002)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Joined);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn flatten_ways_reports_broken_when_gaps_exceed_tolerance() {
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(3, 0.0, 10.0), n(4, 0.0, 11.0)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Broken);
        assert!(out.is_empty());
    }

    /// build a way with the given nodes (tags/info irrelevant to geometry)
    fn way(id: u64, nodes: Vec<Node>) -> Way {
        Way {
            id,
            tags: Arc::new(HashMap::new()),
            info: Arc::new(HashMap::new()),
            nodes,
            role: String::new(),
        }
    }

    /// a way with a relation member role
    fn way_role(id: u64, role: &str, nodes: Vec<Node>) -> Way {
        Way {
            role: role.to_string(),
            ..way(id, nodes)
        }
    }

    /// a square ring of side `side` degrees with its south-west corner at (lat, lon);
    /// node ids start at `id0`
    fn square(id0: u64, lat: f64, lon: f64, side: f64) -> Vec<Node> {
        vec![
            n(id0, lat, lon),
            n(id0 + 1, lat, lon + side),
            n(id0 + 2, lat + side, lon + side),
            n(id0 + 3, lat + side, lon),
            n(id0, lat, lon),
        ]
    }

    #[test]
    fn relation_flatten_ways_skips_empty_ways_without_panic() {
        // a clipped extract can leave a way with no nodes; it must be ignored,
        // not panic the index-based joining pipeline
        let rel = Relation {
            id: 1,
            tags: Arc::new(HashMap::new()),
            info: Arc::new(HashMap::new()),
            ways: vec![
                way(2, Vec::new()),
                way(1, vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)]),
            ],
            stops: Vec::new(),
            members: Vec::new(),
            in_route_master: false,
            route_masters: Vec::new(),
            stop_area_ids: Vec::new(),
        };
        let (out, status) = rel.flatten_ways(50.0, false);
        assert_eq!(status, ParseStatus::Ok);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2]);
    }

    #[test]
    fn relation_flatten_ways_all_empty_is_broken() {
        let rel = Relation {
            id: 1,
            tags: Arc::new(HashMap::new()),
            info: Arc::new(HashMap::new()),
            ways: vec![way(2, Vec::new())],
            stops: Vec::new(),
            members: Vec::new(),
            in_route_master: false,
            route_masters: Vec::new(),
            stop_area_ids: Vec::new(),
        };
        let (out, status) = rel.flatten_ways(50.0, true);
        assert_eq!(status, ParseStatus::Broken);
        assert!(out.is_empty());
    }

    #[test]
    fn way_flatten_ways_empty_is_broken_without_panic() {
        // closing an empty way used to panic on closed[0] in close_linestring
        let (out, status) = way(1, Vec::new()).flatten_ways(50.0, true);
        assert_eq!(status, ParseStatus::Broken);
        assert!(out.is_empty());
    }

    #[test]
    fn relation_flatten_ways_ignores_a_disconnected_platform_way() {
        // PTv2: a platform way beside the road is not part of the itinerary; it used
        // to be chained in and break (or zig-zag) a perfectly connected route
        let rel = relation_with_ways(vec![
            way(1, vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001)]),
            way_role(
                9,
                "platform",
                vec![n(91, 0.0001, 0.0004), n(92, 0.0001, 0.0006)],
            ),
            way(2, vec![n(2, 0.0, 0.001), n(3, 0.0, 0.002)]),
        ]);
        let (out, status) = rel.flatten_ways(50.0, false);
        assert_eq!(status, ParseStatus::Ok);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 3]);
        // the platform way is still available on the relation
        assert_eq!(rel.ways.len(), 3);
        assert_eq!(rel.ways[1].role, "platform");
    }

    #[test]
    fn relation_flatten_ways_ignores_platform_areas_and_stop_ways() {
        // a closed platform area and a stop_entry_only way would otherwise be
        // merged into the linestring with the 500 m tolerance
        let rel = relation_with_ways(vec![
            way_role(8, "platform_exit_only", square(81, 0.0001, 0.0, 0.0001)),
            way(1, vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001)]),
            way_role(9, "platform", square(91, 0.0001, 0.0005, 0.0001)),
            way(2, vec![n(2, 0.0, 0.001), n(3, 0.0, 0.002)]),
            way_role(
                7,
                "stop_entry_only",
                vec![n(71, 0.0, 0.0021), n(72, 0.0, 0.0022)],
            ),
        ]);
        let (out, status) = rel.flatten_ways(500.0, false);
        assert_eq!(status, ParseStatus::Ok);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 3]);
    }

    #[test]
    fn relation_flatten_ways_only_platforms_is_broken() {
        let rel = relation_with_ways(vec![way_role(
            9,
            "platform",
            vec![n(91, 0.0, 0.0), n(92, 0.0, 0.001)],
        )]);
        let (out, status) = rel.flatten_ways(50.0, false);
        assert_eq!(status, ParseStatus::Broken);
        assert!(out.is_empty());
    }

    #[test]
    fn relation_flatten_ways_keeps_forward_backward_and_hail_and_ride_ways() {
        let rel = relation_with_ways(vec![
            way_role(1, "forward", vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001)]),
            way(2, vec![n(2, 0.0, 0.001), n(3, 0.0, 0.002)]),
            way_role(3, "backward", vec![n(3, 0.0, 0.002), n(4, 0.0, 0.003)]),
            way_role(4, "hail_and_ride", vec![n(4, 0.0, 0.003), n(5, 0.0, 0.004)]),
        ]);
        let (out, status) = rel.flatten_ways(50.0, false);
        assert_eq!(status, ParseStatus::Ok);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn is_itinerary_role_matches_route_way_roles_only() {
        for role in ["", "forward", "backward", "hail_and_ride"] {
            assert!(is_itinerary_role(role), "{:?}", role);
        }
        for role in [
            "platform",
            "platform_entry_only",
            "platform_exit_only",
            "stop",
            "stop_entry_only",
            "stop_exit_only",
            "outer",
            "inner",
        ] {
            assert!(!is_itinerary_role(role), "{:?}", role);
        }
    }

    #[test]
    fn polygons_do_not_apply_the_itinerary_role_filter() {
        // the multipolygon path keeps treating outer/inner (and roleless) ways as rings
        let sq = square(1, 0.0, 0.0, 1.0);
        let r = relation_with_ways(vec![
            way_role(
                1,
                "outer",
                vec![sq[0].clone(), sq[1].clone(), sq[2].clone()],
            ),
            way(2, vec![sq[2].clone(), sq[3].clone(), sq[0].clone()]),
            way_role(3, "inner", square(11, 0.4, 0.4, 0.2)),
        ]);
        let (polys, status) = r.polygons(50.0);
        assert_eq!(status, ParseStatus::Ok);
        assert_eq!(polys.len(), 1);
        assert_eq!(polys[0].len(), 2);
        assert_eq!(ring_ids(&polys[0][0]), vec![1, 2, 3, 4, 1]);
    }

    #[test]
    fn way_with_free_endpoint_finds_a_chain_end() {
        let ways = vec![
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
        ];
        assert_eq!(way_with_free_endpoint(&ways), Some(1));
        // a loop has no free endpoint
        let ring = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(2, 0.0, 1.0), n(3, 1.0, 1.0)],
            vec![n(3, 1.0, 1.0), n(1, 0.0, 0.0)],
        ];
        assert_eq!(way_with_free_endpoint(&ring), None);
    }

    #[test]
    fn flatten_ways_sorts_a_chain_whose_first_way_is_in_the_middle() {
        // ways: A-B-C-D-E given as [C, A, E, B, D]: the greedy walk from C goes
        // C,B,A then cannot reach D,E (gaps > tolerance), so it must restart from
        // a way with a free endpoint (A or E)
        let a = vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)];
        let b = vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)];
        let c = vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)];
        let d = vec![n(4, 0.0, 3.0), n(5, 0.0, 4.0)];
        let e = vec![n(5, 0.0, 4.0), n(6, 0.0, 5.0)];
        let (out, status) = flatten_ways(&vec![c, a, e, b, d], 50.0);
        assert_eq!(status, ParseStatus::Sorted);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn flatten_ways_splices_a_loop_listed_apart_from_the_route() {
        // route 1-2-3-4 goes round the loop 2-5-6-2 at node 2 (an interior node of
        // the chain), but the loop ways are listed after the rest of the route
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
            vec![n(2, 0.0, 1.0), n(5, 1.0, 1.0)],
            vec![n(5, 1.0, 1.0), n(6, 1.0, 2.0)],
            vec![n(6, 1.0, 2.0), n(2, 0.0, 1.0)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Sorted);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 5, 6, 2, 3, 4]);
    }

    #[test]
    fn flatten_ways_splices_a_loop_at_the_end_of_an_out_and_back_stem() {
        // 1-2, stem 2-3 out and back, loop 3-5-6-3 listed last, then 2-4
        let stem = vec![n(3, 0.0, 2.0), n(2, 0.0, 1.0)];
        let ways = vec![
            vec![n(2, 0.0, 1.0), n(1, 0.0, 0.0)],
            stem.clone(),
            stem,
            vec![n(2, 0.0, 1.0), n(4, -1.0, 1.0)],
            vec![n(5, 1.0, 2.0), n(3, 0.0, 2.0)],
            vec![n(5, 1.0, 2.0), n(6, 1.0, 3.0)],
            vec![n(3, 0.0, 2.0), n(6, 1.0, 3.0)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Sorted);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 3, 5, 6, 3, 2, 4]);
    }

    #[test]
    fn flatten_ways_splices_a_loop_then_joins_a_gap() {
        // loop listed apart and a 1 m gap between 4 and 7
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001)],
            vec![n(2, 0.0, 0.001), n(4, 0.0, 0.002)],
            vec![n(7, 0.0, 0.00201), n(8, 0.0, 0.003)],
            vec![n(2, 0.0, 0.001), n(5, 0.001, 0.001)],
            vec![n(5, 0.001, 0.001), n(2, 0.0, 0.001)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::JoinedSorted);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 5, 2, 4, 7, 8]);
    }

    #[test]
    fn flatten_ways_splices_a_detour_into_a_circular_route() {
        // circular route 1-2-3-4-1 with the detour loop 2-5-6-2 listed apart:
        // the route still starts and ends at 1
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(2, 0.0, 1.0), n(3, 1.0, 1.0)],
            vec![n(3, 1.0, 1.0), n(4, 1.0, 0.0)],
            vec![n(4, 1.0, 0.0), n(1, 0.0, 0.0)],
            vec![n(2, 0.0, 1.0), n(5, -1.0, 1.0)],
            vec![n(5, -1.0, 1.0), n(6, -1.0, 2.0)],
            vec![n(6, -1.0, 2.0), n(2, 0.0, 1.0)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Sorted);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 5, 6, 2, 3, 4, 1]);
    }

    #[test]
    fn flatten_ways_splices_a_detour_with_more_nodes_than_the_circular_route() {
        // circular route 1-2-3-4-1 and a short detour 2-5-6-7-8-9-2 with more
        // nodes: the shorter one in metres is the detour
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(2, 0.0, 1.0), n(3, 1.0, 1.0)],
            vec![n(3, 1.0, 1.0), n(4, 1.0, 0.0)],
            vec![n(4, 1.0, 0.0), n(1, 0.0, 0.0)],
            vec![
                n(2, 0.0, 1.0),
                n(5, -0.01, 1.0),
                n(6, -0.01, 1.01),
                n(7, -0.01, 1.02),
                n(8, 0.0, 1.02),
                n(9, 0.0, 1.01),
                n(2, 0.0, 1.0),
            ],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Sorted);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 5, 6, 7, 8, 9, 2, 3, 4, 1]);
    }

    #[test]
    fn splice_loops_keeps_the_order_of_two_loops_at_the_same_node() {
        let pieces = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![
                n(2, 0.0, 1.0),
                n(5, 1.0, 1.0),
                n(6, 1.0, 2.0),
                n(2, 0.0, 1.0),
            ],
            vec![
                n(2, 0.0, 1.0),
                n(7, -1.0, 1.0),
                n(8, -1.0, 2.0),
                n(2, 0.0, 1.0),
            ],
        ];
        let (out, _) = splice_loops(&pieces).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 5, 6, 2, 7, 8, 2, 3]);
    }

    #[test]
    fn flatten_ways_splices_a_loop_whose_ways_close_only_once_sorted() {
        // route 1-2-3-4 with the loop 2-5-6-2 at node 2, its ways mixed with the
        // route's: they only make a closed piece after the proximity sort
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(5, 1.0, 1.0), n(6, 1.0, 2.0)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
            vec![n(2, 0.0, 1.0), n(5, 1.0, 1.0)],
            vec![n(6, 1.0, 2.0), n(2, 0.0, 1.0)],
        ];
        assert!(splice_loops(&first_pass(&ways)).is_none());
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Sorted);
        assert_eq!(out.len(), 1);
        assert_eq!(ids(&out[0]), vec![1, 2, 6, 5, 2, 3, 4]);
    }

    #[test]
    fn splice_loops_ignores_a_loop_that_touches_nothing() {
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(5, 1.0, 1.0), n(6, 1.0, 2.0), n(5, 1.0, 1.0)],
        ];
        assert!(splice_loops(&ways).is_none());
    }

    #[test]
    fn flatten_ways_still_broken_when_no_chain_exists() {
        // a fork: A-B and C both end at node 2 but D is far away
        let ways = vec![
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(4, 0.0, 10.0), n(5, 0.0, 11.0)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Broken);
        assert!(out.is_empty());
    }

    #[test]
    fn flatten_ways_drives_a_dead_end_listed_once_out_and_back() {
        // 1-2-3-4 with a dead end 2-10 off the middle of the first way
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(2, 0.0, 1.0), n(10, 0.1, 1.0)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Sorted);
        let ids: Vec<u64> = out[0].iter().map(|n| n.id).collect();
        assert_eq!(ids, vec![1, 2, 10, 2, 3, 4]);
    }

    #[test]
    fn flatten_ways_drives_a_dead_end_out_and_back_before_joining_a_gap() {
        // the same route, with a tolerance that would join 4 to the dead end 10
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(2, 0.0, 1.0), n(10, 0.1, 1.0)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
        ];
        let (out, status) = flatten_ways(&ways, 1_000_000.0);
        assert_eq!(status, ParseStatus::Sorted);
        assert_eq!(ids(&out[0]), vec![1, 2, 10, 2, 3, 4]);
        let oneway = HashSet::from([(2, 10)]);
        let (_, status) = flatten_ways_oneway(&ways, 1_000_000.0, &oneway);
        assert_eq!(status, ParseStatus::JoinedSorted);
    }

    #[test]
    fn flatten_ways_jumps_gaps_between_chains_of_ways_that_share_a_node() {
        // 2-3 continues 1-2 but is listed after 5-6, across a gap: joining in the
        // listed order would jump 2 to 5 and back from 6 to 2
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(5, 0.0, 2.1), n(6, 0.0, 3.0)],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
        ];
        let (out, status) = flatten_ways(&ways, 1_000_000.0);
        assert_eq!(status, ParseStatus::JoinedSorted);
        assert_eq!(ids(&out[0]), vec![1, 2, 3, 5, 6]);
    }

    #[test]
    fn flatten_ways_does_not_drive_a_one_way_dead_end_out_and_back() {
        // the same dead end 2-10, on a one-way street in either direction
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(2, 0.0, 1.0), n(10, 0.1, 1.0)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
        ];
        for step in [(2, 10), (10, 2)] {
            let (_, status) = flatten_ways_oneway(&ways, 50.0, &HashSet::from([step]));
            assert_eq!(status, ParseStatus::Broken);
        }
    }

    #[test]
    fn flatten_ways_does_not_turn_around_the_last_way_listed() {
        // same fork, but the dead end is listed last, so it is where the route ends
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
            vec![n(2, 0.0, 1.0), n(10, 0.1, 1.0)],
        ];
        let (_, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Broken);
    }

    #[test]
    fn flatten_ways_does_not_drive_back_over_more_than_a_quarter_of_the_route() {
        // the dead end 2-10 is longer than a quarter of all the ways
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(2, 0.0, 1.0), n(10, 1.5, 1.0)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
        ];
        let (_, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Broken);
    }

    #[test]
    fn flatten_ways_goes_round_a_loop_at_the_end_of_a_stem_in_one_way_once() {
        // way 2-20-21-22-23-21: a stem to node 21 and a loop back to it, in one way
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![
                n(2, 0.0, 1.0),
                n(20, 0.05, 1.0),
                n(21, 0.1, 1.0),
                n(22, 0.1, 1.05),
                n(23, 0.15, 1.0),
                n(21, 0.1, 1.0),
            ],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Sorted);
        let ids: Vec<u64> = out[0].iter().map(|n| n.id).collect();
        assert_eq!(ids, vec![1, 2, 20, 21, 22, 23, 21, 20, 2, 3]);
    }

    #[test]
    fn flatten_ways_drives_a_dead_end_out_and_back_when_only_its_tip_is_listed_twice() {
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(2, 0.0, 1.0), n(10, 0.05, 1.0)],
            vec![n(10, 0.05, 1.0), n(11, 0.1, 1.0)],
            vec![n(11, 0.1, 1.0), n(10, 0.05, 1.0)],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Sorted);
        let ids: Vec<u64> = out[0].iter().map(|n| n.id).collect();
        assert_eq!(ids, vec![1, 2, 10, 11, 10, 2, 3]);
    }

    #[test]
    fn flatten_ways_removes_one_small_way_that_forks_the_route() {
        // 0.001 degrees of stub at node 3 of a route 4 degrees long. Listed
        // first, it is taken as an end of the route, which then has three
        let ways = vec![
            vec![n(3, 0.0, 2.0), n(30, 0.001, 2.0)],
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
            vec![n(4, 0.0, 3.0), n(5, 0.0, 4.0)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::WayRemoved);
        let ids: Vec<u64> = out[0].iter().map(|n| n.id).collect();
        assert_eq!(ids, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn flatten_ways_removes_one_small_group_away_from_the_route() {
        // ways 40-41-42 touch each other but not the route, and are too far to join
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(40, 1.0, 1.0), n(41, 1.0, 1.001)],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(41, 1.0, 1.001), n(42, 1.0, 1.002)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::GroupRemoved);
        let ids: Vec<u64> = out[0].iter().map(|n| n.id).collect();
        assert_eq!(ids, vec![1, 2, 3, 4]);
    }

    #[test]
    fn flatten_ways_does_not_remove_more_than_the_removable_share() {
        // the stub at node 3 is 0.1 degrees of a route 4.1 degrees long
        let ways = vec![
            vec![n(3, 0.0, 2.0), n(30, 0.1, 2.0)],
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
            vec![n(4, 0.0, 3.0), n(5, 0.0, 4.0)],
        ];
        let (_, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Broken);
    }

    #[test]
    fn without_repeats_keeps_the_first_time_each_way_is_listed() {
        let (a, b) = (
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
        );
        let a_back: Vec<Node> = a.iter().rev().cloned().collect();
        let ways = vec![a.clone(), a_back, b.clone(), a.clone()];
        assert_eq!(without_repeats(&ways), vec![a, b]);
    }

    #[test]
    fn flatten_ways_removes_duplicates_when_nothing_else_gives_a_line() {
        // 2-3 is listed again at the end, where it is one end too many
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
            vec![n(4, 0.0, 3.0), n(5, 0.0, 4.0)],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::DuplicatesRemoved);
        let ids: Vec<u64> = out[0].iter().map(|n| n.id).collect();
        assert_eq!(ids, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn flatten_ways_does_not_remove_a_way_cut_by_the_extract() {
        // the one-node way at node 3 is all the extract has of a third way there
        let ways = vec![
            vec![n(3, 0.0, 2.0)],
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)],
            vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
        ];
        let (_, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Broken);
    }

    #[test]
    fn flatten_ways_keeps_a_one_node_way_when_driving_a_dead_end_out_and_back() {
        // the one-node way (a way clipped by the extract) is too far to join
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(2, 0.0, 1.0), n(10, 0.1, 1.0)],
            vec![n(50, 0.0, 10.0)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
        ];
        let (_, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Broken);
    }

    #[test]
    fn flatten_ways_does_not_turn_around_the_road_from_a_listed_out_and_back_start() {
        // starts 1-5-1 (listed twice), then 1-2, a dead end 2-10 and 2-3; the road
        // 1-2 is shorter than the dead end but leads to where the route starts
        let ways = vec![
            vec![n(5, 0.0, -0.1), n(1, 0.0, 0.0)],
            vec![n(1, 0.0, 0.0), n(5, 0.0, -0.1)],
            vec![n(1, 0.0, 0.0), n(2, 0.0, 0.2)],
            vec![n(2, 0.0, 0.2), n(10, 0.3, 0.2)],
            vec![n(2, 0.0, 0.2), n(3, 0.0, 1.2)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Sorted);
        let mut ids: Vec<u64> = out[0].iter().map(|n| n.id).collect();
        if ids[0] == 3 {
            ids.reverse();
        }
        assert_eq!(ids, vec![1, 5, 1, 2, 10, 2, 3]);
    }

    #[test]
    fn flatten_ways_drives_dead_ends_from_one_junction_in_listed_order() {
        // dead ends 2-10 (longer) and 2-11 off the middle of way 1-2-3, with the
        // way 3-4 listed between them
        let ways = vec![
            vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0), n(3, 0.0, 2.0)],
            vec![n(2, 0.0, 1.0), n(10, 0.1, 1.0)],
            vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)],
            vec![n(2, 0.0, 1.0), n(11, -0.05, 1.0)],
            vec![n(4, 0.0, 3.0), n(5, 0.0, 4.0)],
        ];
        let (out, status) = flatten_ways(&ways, 50.0);
        assert_eq!(status, ParseStatus::Sorted);
        let ids: Vec<u64> = out[0].iter().map(|n| n.id).collect();
        assert_eq!(ids, vec![1, 2, 10, 2, 11, 2, 3, 4, 5]);
    }

    #[test]
    fn close_if_needed_keeps_the_flatten_status_for_an_already_closed_ring() {
        // a ring rescued by sorting that is already closed must stay Sorted,
        // not be downgraded to Ok by the closing step
        let ring = vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001), n(1, 0.0, 0.0)];
        let (out, status) = close_if_needed(vec![ring], ParseStatus::Sorted, 50.0, true);
        assert_eq!(status, ParseStatus::Sorted);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn close_if_needed_unions_sorted_flatten_with_a_joined_close() {
        // sorted during flatten, then the ring ends had to be joined within
        // tolerance -> both workarounds must be reported
        let open_ring = vec![n(1, 0.0, 0.0), n(2, 0.0, 0.001), n(3, 0.0, 0.0001)];
        let (out, status) = close_if_needed(vec![open_ring], ParseStatus::Sorted, 50.0, true);
        assert_eq!(status, ParseStatus::JoinedSorted);
        assert_eq!(out[0][0], out[0][out[0].len() - 1]);
    }

    fn relation_with_ways(ways: Vec<Way>) -> Relation {
        Relation {
            id: 1,
            tags: Arc::new(HashMap::new()),
            info: Arc::new(HashMap::new()),
            ways,
            stops: vec![],
            members: Vec::new(),
            in_route_master: false,
            route_masters: Vec::new(),
            stop_area_ids: Vec::new(),
        }
    }

    fn way_tagged(id: u64, tags: &[(&str, &str)], nodes: Vec<Node>) -> Way {
        let tags = tags.iter().map(|(k, v)| (k.to_string(), v.to_string()));
        Way {
            tags: Arc::new(tags.collect()),
            ..way(id, nodes)
        }
    }

    #[test]
    fn flatten_ways_reverses_a_line_that_goes_against_most_of_its_oneways() {
        // listed 1-2-3-4, but the 2-1 and 4-3 streets are one-way the other way
        // and outweigh the short 2-3 one that agrees
        let rel = relation_with_ways(vec![
            way_tagged(
                1,
                &[("oneway", "yes")],
                vec![n(2, 0.0, 0.01), n(1, 0.0, 0.0)],
            ),
            way_tagged(
                2,
                &[("oneway", "yes")],
                vec![n(2, 0.0, 0.01), n(3, 0.0, 0.011)],
            ),
            way_tagged(
                3,
                &[("oneway", "-1")],
                vec![n(3, 0.0, 0.011), n(4, 0.0, 0.02)],
            ),
        ]);
        let (out, status) = rel.flatten_ways(50.0, false);
        assert_eq!(status, ParseStatus::Ok);
        assert_eq!(ids(&out[0]), vec![4, 3, 2, 1]);
    }

    #[test]
    fn flatten_ways_keeps_a_line_that_follows_most_of_its_oneways() {
        // only the short middle street is against; a roundabout counts as one-way
        // and oneway:bus overrides oneway
        let rel = relation_with_ways(vec![
            way_tagged(
                1,
                &[("junction", "roundabout")],
                vec![n(1, 0.0, 0.0), n(2, 0.0, 0.01)],
            ),
            way_tagged(
                2,
                &[("oneway", "-1")],
                vec![n(2, 0.0, 0.01), n(3, 0.0, 0.011)],
            ),
            way_tagged(
                3,
                &[("oneway", "-1"), ("oneway:bus", "no")],
                vec![n(3, 0.0, 0.011), n(4, 0.0, 0.02)],
            ),
            // a contraflow bus lane is not one-way for the bus
            way_tagged(
                4,
                &[("oneway", "-1"), ("busway:left", "opposite_lane")],
                vec![n(4, 0.0, 0.02), n(5, 0.0, 0.04)],
            ),
            way_tagged(
                5,
                &[("oneway", "-1"), ("lanes:bus:forward", "1")],
                vec![n(5, 0.0, 0.04), n(6, 0.0, 0.06)],
            ),
            // a bus lane with the traffic, or a ban on going back, keeps it one-way
            way_tagged(
                6,
                &[("oneway", "yes"), ("lanes:bus:forward", "1")],
                vec![n(6, 0.0, 0.06), n(7, 0.0, 0.08)],
            ),
            way_tagged(
                7,
                &[("oneway", "yes"), ("bus:backward", "no")],
                vec![n(7, 0.0, 0.08), n(8, 0.0, 0.1)],
            ),
        ]);
        let (out, _) = rel.flatten_ways(50.0, false);
        assert_eq!(ids(&out[0]), vec![1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn flatten_ways_does_not_reverse_a_rail_route() {
        let mut rel = relation_with_ways(vec![way_tagged(
            1,
            &[("oneway", "-1")],
            vec![n(2, 0.0, 0.01), n(1, 0.0, 0.0)],
        )]);
        rel.tags = Arc::new(HashMap::from([("route".to_string(), "tram".to_string())]));
        let (out, _) = rel.flatten_ways(50.0, false);
        assert_eq!(ids(&out[0]), vec![2, 1]);
        rel.tags = Arc::new(HashMap::from([("route".to_string(), "bus".to_string())]));
        let (out, _) = rel.flatten_ways(50.0, false);
        assert_eq!(ids(&out[0]), vec![1, 2]);
    }

    fn ring_ids(ring: &[Node]) -> Vec<u64> {
        ring.iter().map(|n| n.id).collect()
    }

    #[test]
    fn polygons_outer_split_in_unordered_ways_is_sorted() {
        let sq = square(1, 0.0, 0.0, 1.0);
        // ring 1-2-3-4-1 split as [3,4,1] + [1,2,3], given in the wrong order
        let r = relation_with_ways(vec![
            way_role(
                1,
                "outer",
                vec![sq[2].clone(), sq[3].clone(), sq[0].clone()],
            ),
            way_role(
                2,
                "outer",
                vec![sq[0].clone(), sq[1].clone(), sq[2].clone()],
            ),
        ]);
        let (polys, status) = r.polygons(50.0);
        // the second way continues the first one by its start, so nothing was out of order
        assert_eq!(status, ParseStatus::Ok);
        assert_eq!(polys.len(), 1);
        assert_eq!(polys[0].len(), 1);
        assert_eq!(ring_ids(&polys[0][0]), vec![3, 4, 1, 2, 3]);
    }

    #[test]
    fn polygons_reports_sorted_when_a_later_way_is_needed_first() {
        let sq = square(1, 0.0, 0.0, 1.0);
        let r = relation_with_ways(vec![
            way_role(1, "outer", vec![sq[0].clone(), sq[1].clone()]),
            way_role(
                2,
                "outer",
                vec![sq[2].clone(), sq[3].clone(), sq[0].clone()],
            ),
            way_role(3, "outer", vec![sq[1].clone(), sq[2].clone()]),
        ]);
        let (polys, status) = r.polygons(50.0);
        assert_eq!(status, ParseStatus::Sorted);
        assert_eq!(ring_ids(&polys[0][0]), vec![1, 2, 3, 4, 1]);
    }

    #[test]
    fn polygons_inner_ring_becomes_a_hole_of_its_outer() {
        let r = relation_with_ways(vec![
            way_role(1, "outer", square(1, 0.0, 0.0, 1.0)),
            way_role(2, "inner", square(11, 0.4, 0.4, 0.2)),
        ]);
        let (polys, status) = r.polygons(50.0);
        assert_eq!(status, ParseStatus::Ok);
        assert_eq!(polys.len(), 1);
        assert_eq!(polys[0].len(), 2);
        assert_eq!(ring_ids(&polys[0][0]), vec![1, 2, 3, 4, 1]);
        assert_eq!(ring_ids(&polys[0][1]), vec![11, 12, 13, 14, 11]);
    }

    #[test]
    fn polygons_two_closed_outers_make_a_multipolygon_and_holes_go_to_the_right_one() {
        let r = relation_with_ways(vec![
            way_role(1, "outer", square(1, 0.0, 0.0, 1.0)),
            way_role(2, "outer", square(21, 5.0, 5.0, 1.0)),
            way_role(3, "inner", square(31, 5.4, 5.4, 0.2)),
        ]);
        let (polys, status) = r.polygons(50.0);
        assert_eq!(status, ParseStatus::Ok);
        assert_eq!(polys.len(), 2);
        assert_eq!(polys[0].len(), 1);
        assert_eq!(polys[1].len(), 2);
        assert_eq!(ring_ids(&polys[1][1]), vec![31, 32, 33, 34, 31]);
    }

    #[test]
    fn polygons_inner_ring_outside_every_outer_is_dropped() {
        let r = relation_with_ways(vec![
            way_role(1, "outer", square(1, 0.0, 0.0, 1.0)),
            way_role(2, "inner", square(11, 5.0, 5.0, 0.2)),
        ]);
        let (polys, _) = r.polygons(50.0);
        assert_eq!(polys.len(), 1);
        assert_eq!(polys[0].len(), 1);
    }

    #[test]
    fn polygons_bridges_a_small_gap_as_joined() {
        let mut sq = square(1, 0.0, 0.0, 1.0);
        // move the closing node a few meters away so the ring is not exactly closed
        sq[4] = n(5, 0.00001, 0.00001);
        let r = relation_with_ways(vec![way_role(1, "outer", sq)]);
        let (polys, status) = r.polygons(50.0);
        assert_eq!(status, ParseStatus::Joined);
        assert_eq!(polys.len(), 1);
        assert_eq!(polys[0][0][0], polys[0][0][polys[0][0].len() - 1]);
    }

    #[test]
    fn polygons_is_broken_when_an_outer_ring_cannot_be_closed() {
        let sq = square(1, 0.0, 0.0, 1.0);
        let r = relation_with_ways(vec![way_role(
            1,
            "outer",
            vec![sq[0].clone(), sq[1].clone(), sq[2].clone()],
        )]);
        let (polys, status) = r.polygons(50.0);
        assert_eq!(status, ParseStatus::Broken);
        assert!(polys.is_empty());
    }

    #[test]
    fn polygons_is_broken_when_an_inner_ring_cannot_be_closed() {
        let hole = square(11, 0.4, 0.4, 0.2);
        let r = relation_with_ways(vec![
            way_role(1, "outer", square(1, 0.0, 0.0, 1.0)),
            way_role(2, "inner", vec![hole[0].clone(), hole[1].clone()]),
        ]);
        let (_, status) = r.polygons(50.0);
        assert_eq!(status, ParseStatus::Broken);
    }

    #[test]
    fn polygons_without_roles_treats_every_way_as_outer() {
        let sq = square(1, 0.0, 0.0, 1.0);
        let r = relation_with_ways(vec![
            way(1, vec![sq[0].clone(), sq[1].clone(), sq[2].clone()]),
            way(2, vec![sq[2].clone(), sq[3].clone(), sq[0].clone()]),
        ]);
        let (polys, status) = r.polygons(50.0);
        assert_eq!(status, ParseStatus::Ok);
        assert_eq!(ring_ids(&polys[0][0]), vec![1, 2, 3, 4, 1]);
    }

    #[test]
    fn polygons_empty_relation_is_broken() {
        let (polys, status) = relation_with_ways(vec![]).polygons(50.0);
        assert_eq!(status, ParseStatus::Broken);
        assert!(polys.is_empty());
    }

    #[test]
    fn way_polygons_closed_way_is_a_single_ring() {
        let (polys, status) = way(1, square(1, 0.0, 0.0, 1.0)).polygons(50.0);
        assert_eq!(status, ParseStatus::Ok);
        assert_eq!(polys.len(), 1);
        assert_eq!(ring_ids(&polys[0][0]), vec![1, 2, 3, 4, 1]);
    }

    #[test]
    fn way_polygons_open_way_is_broken() {
        let sq = square(1, 0.0, 0.0, 1.0);
        let (polys, status) =
            way(1, vec![sq[0].clone(), sq[1].clone(), sq[2].clone()]).polygons(50.0);
        assert_eq!(status, ParseStatus::Broken);
        assert!(polys.is_empty());
    }

    #[test]
    fn point_in_ring_even_odd() {
        let sq = square(1, 0.0, 0.0, 1.0);
        assert!(point_in_ring(&n(9, 0.5, 0.5), &sq));
        assert!(!point_in_ring(&n(9, 1.5, 0.5), &sq));
        assert!(!point_in_ring(&n(9, 0.5, -0.5), &sq));
    }

    #[test]
    fn convert_exposes_way_order_for_unsorted_route() {
        let mut r = relation_with_ways(vec![
            way(30, vec![n(3, 0.0, 2.0), n(4, 0.0, 3.0)]),
            way(10, vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)]),
            way(20, vec![n(2, 0.0, 1.0), n(3, 0.0, 2.0)]),
        ]);
        r.stops = vec![n(1, 0.0, 0.0)];
        let (lines, way_order, _) = r.convert_with_order(&Workarounds::default());
        assert_eq!(lines.len(), 1);
        assert!(way_order == vec![10, 20, 30] || way_order == vec![30, 20, 10]);
    }

    #[test]
    fn convert_anchors_closed_loop_at_first_stop_and_returns_way_order() {
        // Closed loop 1 -> 2 -> 3 -> 4 -> 1 listed starting at way 20 (2 -> 3),
        // while the first stop is at node 4 (start of way 40).
        let mut r = relation_with_ways(vec![
            way(20, vec![n(2, 0.0, 1.0), n(3, 1.0, 1.0)]),
            way(30, vec![n(3, 1.0, 1.0), n(4, 1.0, 0.0)]),
            way(40, vec![n(4, 1.0, 0.0), n(1, 0.0, 0.0)]),
            way(10, vec![n(1, 0.0, 0.0), n(2, 0.0, 1.0)]),
        ]);
        r.stops = vec![n(4, 1.0, 0.0)];
        let (lines, way_order, _) = r.convert_with_order(&Workarounds::default());
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].first().unwrap().id, 4);
        assert_eq!(lines[0].last().unwrap().id, 4);
        assert_eq!(way_order, vec![40, 10, 20, 30]);
    }

    #[test]
    fn convert_anchors_figure_eight_loop_with_unsplit_roundabout() {
        // Models relation 3421863: figure-8 visiting terminus node 1 twice
        // (Loop 1: 1->2->rb(3..6)->7->1, Loop 2: 1->8->9->1), with an unsplit
        // closed roundabout between node 3 and node 5 that splits first_pass.
        let mut r = relation_with_ways(vec![
            way(101, vec![n(1, 0.0, 0.0), n(2, 0.0, 0.01)]),
            way(102, vec![n(2, 0.0, 0.01), n(3, 0.0, 0.02)]),
            // Unsplit closed roundabout entered at 3, exited at 5 (its own start is 4)
            {
                let mut rb = way(
                    103,
                    vec![
                        n(4, 0.001, 0.021),
                        n(5, 0.002, 0.02),
                        n(6, 0.001, 0.019),
                        n(3, 0.0, 0.02),
                        n(4, 0.001, 0.021),
                    ],
                );
                std::sync::Arc::make_mut(&mut rb.tags)
                    .insert("junction".into(), "roundabout".into());
                rb
            },
            way(104, vec![n(5, 0.002, 0.02), n(7, 0.01, 0.01)]),
            way(105, vec![n(7, 0.01, 0.01), n(1, 0.0, 0.0)]),
            // Loop 2 starting at terminus node 1
            way(201, vec![n(1, 0.0, 0.0), n(8, -0.01, -0.01)]),
            way(202, vec![n(8, -0.01, -0.01), n(9, 0.0, -0.02)]),
            way(203, vec![n(9, 0.0, -0.02), n(1, 0.0, 0.0)]),
        ]);
        r.stops = vec![n(1, 0.0, 0.0)];
        let (lines, way_order, _) = r.convert_with_order(&Workarounds::default());
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].first().unwrap().id, 1);
        assert_eq!(way_order, vec![101, 102, 103, 104, 105, 201, 202, 203]);
    }

    /// 1 -> 2, a roundabout 2 -> 11 -> 5 -> 12 -> 2 whose way starts at its
    /// node number `start`, and 5 -> 7
    fn through_roundabout(start: usize) -> Vec<Way> {
        let ring = [
            n(2, 0.0, 0.01),
            n(11, 0.0005, 0.0105),
            n(5, 0.001, 0.01),
            n(12, 0.0005, 0.0095),
        ];
        let mut nodes: Vec<Node> = (0..5).map(|k| ring[(start + k) % 4].clone()).collect();
        nodes[4] = nodes[0].clone();
        vec![
            way(10, vec![n(1, -0.01, 0.01), n(2, 0.0, 0.01)]),
            way_tagged(50, &[("junction", "roundabout")], nodes),
            way(20, vec![n(5, 0.001, 0.01), n(7, 0.01, 0.01)]),
        ]
    }

    /// the roundabouts the report says were cut: the way, the entry and the exit
    fn cuts(report: &Report) -> Vec<(u64, u64, u64)> {
        assert!(report.issues.iter().all(|i| i.check == "roundabouts_cut"));
        let node = |i: &crate::parser::report::Issue, key: &str| i.data[key].as_u64().unwrap();
        let cut = |i: &crate::parser::report::Issue| {
            (
                i.elements[0].id,
                node(i, "entry_node"),
                node(i, "exit_node"),
            )
        };
        report.issues.iter().map(cut).collect()
    }

    #[test]
    fn convert_drives_a_roundabout_listed_whole_from_its_entry_to_its_exit() {
        for start in 0..4 {
            let r = relation_with_ways(through_roundabout(start));
            let (lines, way_order, report) = r.convert_with_order(&Workarounds::default());
            assert_eq!(lines.len(), 1);
            assert_eq!(ids(&lines[0]), vec![1, 2, 11, 5, 7], "start {}", start);
            assert_eq!(way_order, vec![10, 50, 20]);
            assert_eq!(cuts(&report), vec![(50, 2, 5)], "start {}", start);
        }
    }

    #[test]
    fn convert_drives_a_roundabout_the_same_way_when_the_route_is_listed_backwards() {
        // nothing else is one-way: the route goes 7 -> 1, round the other half
        for start in 0..4 {
            let mut ways = through_roundabout(start);
            ways.reverse();
            let (lines, _) = relation_with_ways(ways).convert(&Workarounds::default());
            assert_eq!(ids(&lines[0]), vec![7, 5, 12, 2, 1], "start {}", start);
        }
    }

    #[test]
    fn convert_takes_the_direction_of_a_roundabout_from_the_other_one_way_streets() {
        // listed 7 -> 1, but 1 -> 2 is one-way and longer than the roundabout
        let mut ways = through_roundabout(1);
        ways[0] = way_tagged(10, &[("oneway", "yes")], ways[0].nodes.clone());
        ways.reverse();
        let (lines, report) = relation_with_ways(ways).convert(&Workarounds::default());
        assert_eq!(ids(&lines[0]), vec![1, 2, 11, 5, 7]);
        assert_eq!(cuts(&report), vec![(50, 2, 5)]);
    }

    #[test]
    fn convert_cuts_a_roundabout_whose_neighbours_are_listed_elsewhere() {
        let mut ways = through_roundabout(3);
        ways.swap(0, 1);
        let (lines, _) = relation_with_ways(ways).convert(&Workarounds::default());
        assert_eq!(ids(&lines[0]), vec![1, 2, 11, 5, 7]);
    }

    #[test]
    fn convert_goes_all_the_way_round_a_roundabout_the_route_turns_around_on() {
        let mut ways = through_roundabout(0);
        ways[2] = way(20, vec![n(2, 0.0, 0.01), n(7, 0.0, 0.02)]);
        let (lines, _) = relation_with_ways(ways).convert(&Workarounds::default());
        assert_eq!(ids(&lines[0]), vec![1, 2, 11, 5, 12, 2, 7]);
    }

    /// `through_roundabout`, plus 11 -> 8 off the roundabout and 8 -> 7,
    /// listed in the order of `order`
    fn round_trip_through_roundabout(start: usize, order: &[u64]) -> Vec<Way> {
        let mut ways = through_roundabout(start);
        ways.push(way(30, vec![n(11, 0.0005, 0.0105), n(8, 0.005, 0.02)]));
        ways.push(way(40, vec![n(8, 0.005, 0.02), n(7, 0.01, 0.01)]));
        let by_id = |id: &u64| ways.iter().find(|w| w.id == *id).unwrap().clone();
        order.iter().map(by_id).collect()
    }

    #[test]
    fn convert_drives_each_pass_through_a_roundabout_from_its_own_entry_to_its_own_exit() {
        // out by one street, back by the same one: half the roundabout each time
        for start in 0..4 {
            let ways = round_trip_through_roundabout(start, &[10, 50, 20, 20, 50, 10]);
            let (lines, report) = relation_with_ways(ways).convert(&Workarounds::default());
            assert_eq!(lines.len(), 1);
            assert_eq!(
                ids(&lines[0]),
                vec![1, 2, 11, 5, 7, 5, 12, 2, 1],
                "start {}",
                start
            );
            assert_eq!(
                cuts(&report),
                vec![(50, 2, 5), (50, 5, 2)],
                "start {}",
                start
            );
        }
    }

    #[test]
    fn convert_leaves_a_roundabout_by_one_street_and_comes_back_by_another() {
        // 11 comes before 5 on the roundabout: out by the first exit, back by the second
        // or out by the second and back by the first, most of the way round
        let cases: [(&[u64], &[u64], u64, u64); 2] = [
            (
                &[10, 50, 30, 40, 20, 50, 10],
                &[1, 2, 11, 8, 7, 5, 12, 2, 1],
                11,
                5,
            ),
            (
                &[10, 50, 20, 40, 30, 50, 10],
                &[1, 2, 11, 5, 7, 8, 11, 5, 12, 2, 1],
                5,
                11,
            ),
        ];
        for (order, expected, exit, entry) in cases {
            for start in 0..4 {
                let ways = round_trip_through_roundabout(start, order);
                let (lines, report) = relation_with_ways(ways).convert(&Workarounds::default());
                assert_eq!(lines.len(), 1);
                assert_eq!(ids(&lines[0]), expected.to_vec(), "start {}", start);
                assert_eq!(cuts(&report), vec![(50, 2, exit), (50, entry, 2)]);
            }
        }
    }

    #[test]
    fn convert_goes_all_the_way_round_a_roundabout_when_cutting_them_is_off() {
        let workarounds = Workarounds {
            cut_roundabouts: false,
            ..Workarounds::default()
        };
        let (lines, report) = relation_with_ways(through_roundabout(0)).convert(&workarounds);
        assert_eq!(ids(&lines[0]), vec![1, 2, 11, 5, 12, 2, 5, 7]);
        assert!(report.issues_of("roundabouts_cut").next().is_none());
        assert!(report.issues_of("gaps_joined").next().is_some());
    }
}
