// what only the pbf reader uses is left unused in wasm, which has no pbf reader
#![cfg_attr(target_arch = "wasm32", allow(unused_imports, unused_macros))]
extern crate crossbeam;
#[cfg(not(target_arch = "wasm32"))]
extern crate osm_pbf_iter;
use std::io::{self, Write};
#[cfg(not(target_arch = "wasm32"))]
mod blob;
pub mod checker;
mod converter;
pub mod entity_checker;
mod linked;
pub mod options;
mod osm;
pub mod output;
pub mod parse_status;
pub mod relation;
pub mod report;
#[cfg(all(feature = "sqlite", not(target_arch = "wasm32")))]
mod sqlite;

use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
use osm_pbf_iter::{
    DenseNodesParser, Node as PbfNode, Primitive, PrimitiveBlock, Relation as PbfRelation,
    RelationMemberType, Way as PbfWay,
};
#[cfg(not(target_arch = "wasm32"))]
use protobuf_iter::{MessageIter, ParseValue};
use rustc_hash::{FxHashMap, FxHashSet};

#[cfg(not(target_arch = "wasm32"))]
use std::{io::BufReader, sync::RwLock, thread};

#[cfg(not(target_arch = "wasm32"))]
use blob::{Blob, Blobs};
use linked::Linked;
use options::Options;
use relation::{Area, Member, Node, PublicTransport, Relation, Tags, Way};
use report::OsmType;

/// Progress logging to stderr, silenced unless the `OSMSM_VERBOSE` env var is set.
macro_rules! progress {
    ($($arg:tt)*) => {
        if std::env::var_os("OSMSM_VERBOSE").is_some() {
            eprint!($($arg)*);
            io::stderr().flush().unwrap();
        }
    };
}

#[derive(Clone, Debug)]
struct NodeData {
    // id: u64,
    lat: f64,
    lon: f64,
    tags: Tags,
}

#[derive(Clone, Debug)]
struct WayData {
    id: u64,
    tags: Tags,
    info: Tags,
    nodes: Vec<u64>,
}

#[derive(Clone, Debug)]
struct RelationData {
    id: u64,
    tags: Tags,
    info: Tags,
    /// (way id, member role) in member order
    ways: Vec<(u64, String)>,
    /// (node id, member role) in member order
    stops: Vec<(u64, String)>,
    /// every member, in member order
    members: Vec<Member>,
}

// u64-keyed sets/maps use rustc-hash's fast (non-cryptographic) FxHasher instead
// of the default SipHash: these are the hot lookups over millions of osm ids.
/// field numbers of a pbf `PrimitiveGroup`
#[cfg(not(target_arch = "wasm32"))]
const NODES: u32 = 1;
#[cfg(not(target_arch = "wasm32"))]
const DENSE_NODES: u32 = 2;
#[cfg(not(target_arch = "wasm32"))]
const WAYS: u32 = 3;
#[cfg(not(target_arch = "wasm32"))]
const RELATIONS: u32 = 4;

#[cfg(not(target_arch = "wasm32"))]
type WayIdsSet = FxHashSet<u64>;
#[cfg(not(target_arch = "wasm32"))]
type NodeIdsSet = FxHashSet<u64>;

/// Tells which ids are in a sorted slice. Asked for ids in increasing order, as they are in
/// a pbf file, it moves through the slice instead of searching it: much faster than a set
#[cfg(not(target_arch = "wasm32"))]
struct SortedIds<'a> {
    ids: &'a [u64],
    /// the ids before this position are less than the last one asked for
    at: usize,
}

#[cfg(not(target_arch = "wasm32"))]
impl<'a> SortedIds<'a> {
    fn new(ids: &'a [u64]) -> Self {
        SortedIds { ids, at: 0 }
    }

    #[inline]
    fn contains(&mut self, id: u64) -> bool {
        if self.at > 0 && self.ids[self.at - 1] >= id {
            self.at = 0;
        }
        if self.ids.get(self.at).is_some_and(|next| *next < id) {
            self.advance(id);
        }
        self.ids.get(self.at) == Some(&id)
    }

    /// moves to the first id that is not less than `id`, in steps that double
    fn advance(&mut self, id: u64) {
        let mut step = 1;
        while self.ids.get(self.at + step).is_some_and(|next| *next < id) {
            self.at += step;
            step *= 2;
        }
        let end = self.ids.len().min(self.at + step);
        self.at += self.ids[self.at..end].partition_point(|next| *next < id);
    }
}

/// One accepted value of a filter condition (the part after `=`, split by `,`)
struct ConditionValue {
    /// whether this value was negated with a leading `!`
    negated: bool,
    /// value to compare against (without the leading `!`)
    value: String,
}

/// A single parsed filter condition (one segment between `&`)
struct Condition {
    /// tag key to look up (without the leading `!`)
    key: String,
    /// whether the key was negated with a leading `!`: the condition is met when the rest of it is not
    key_negated: bool,
    /// accepted values (after `=`); `None` when the condition only checks key presence/absence
    values: Option<Vec<ConditionValue>>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct MessageRelations {
    relations: Vec<RelationData>,
    stop_ids: NodeIdsSet,
    way_ids: WayIdsSet,
    /// the relations that can be linked to the routes
    linked: Vec<RelationData>,
    /// `route=*` of the `type=route` relations
    route_modes: FxHashMap<u64, Option<String>>,
    /// what every blob has, by its position in the file: see `Parser::primitive_types`
    blob_types: Vec<(usize, u8)>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct MessageWays {
    ways: Vec<WayData>,
    relations_ways: FxHashMap<u64, WayData>,
    node_ids: Vec<u64>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct MessageNodes {
    nodes: FxHashMap<u64, NodeData>,
}

/// `Read` adapter whose `read` only returns less than asked at end of input: a `BufReader`
/// also does when what is asked straddles its buffer.
struct ReadFull<R>(R);

impl<R: Read> Read for ReadFull<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut n = 0;
        while n < buf.len() {
            match self.0.read(&mut buf[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(n)
    }
}

/// Main class that parses a pbf file and maintains a cache of relations/ways/nodes
/// then provides methods to access the public transports (PTv2) inside that (cached) file
#[derive(Clone)]
pub struct Parser {
    relations: Vec<RelationData>,
    relations_ways: FxHashMap<u64, WayData>,
    ways: Vec<WayData>,
    nodes: FxHashMap<u64, NodeData>,
    /// what is linked to the relations: route masters, stop areas, stations
    linked: Linked,
    options: Options,
    cpus: usize,
}

/// Sequential iterator that returns a Relation on each turn
pub struct ParserRelationIterator {
    index: usize,
    data: Parser,
}

/// Main class, it parses the pbf file on new() and maintains an internal cache
/// of relations / ways / nodes, to build on the fly PublicTransport representations
impl Parser {
    /// parse a filter string into conditions once, so it is not re-parsed for every element.
    /// format of tag_conditions:
    /// "tag_key" (has the tag with any value)
    /// "!tag_key" (does not have the tag)
    /// "tag_key=tag_value" (equality with one value)
    /// "tag_key=!tag_value" (negation)
    /// "!tag_key=tag_value" (does not have the tag with that value: it has another one, or no tag)
    /// "tag_key=tag_value,tag_value2&tag_key2=tag_value3" (comma means OR, & means AND)
    /// "tag_key=!tag_value,!tag_value2&tag_key2=tag_value3" (negation works with individual values)
    fn parse_filters(filters: &str) -> Vec<Condition> {
        filters
            .split('&')
            .map(|condition| {
                let mut condition_split = condition.split('=');
                let key = condition_split.next().unwrap();
                let (key, key_negated) = match key.strip_prefix('!') {
                    Some(stripped) => (stripped.to_string(), true),
                    None => (key.to_string(), false),
                };
                let values = condition_split.next().map(|values| {
                    values
                        .split(',')
                        .map(|value| match value.strip_prefix('!') {
                            Some(stripped) => ConditionValue {
                                negated: true,
                                value: stripped.to_string(),
                            },
                            None => ConditionValue {
                                negated: false,
                                value: value.to_string(),
                            },
                        })
                        .collect()
                });
                Condition {
                    key,
                    key_negated,
                    values,
                }
            })
            .collect()
    }

    /// check an element's tags against pre-parsed filter conditions (see `parse_filters`).
    /// `get_tags` yields the element's tags as `(key, value)` pairs and is called once per
    /// condition, matching the way both relations and ways expose their tags.
    fn matches_conditions<'a, I, F>(mut get_tags: F, conditions: &[Condition]) -> bool
    where
        F: FnMut() -> I,
        I: Iterator<Item = (&'a str, &'a str)>,
    {
        for condition in conditions {
            let tag = get_tags().find(|&kv| kv.0 == condition.key);
            let found = tag.is_some_and(|(_, tag_value)| match &condition.values {
                Some(values) => values
                    .iter()
                    .any(|cv| (tag_value == cv.value) != cv.negated),
                None => true,
            });
            if found == condition.key_negated {
                return false;
            }
        }
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    /// collect the optional osm metadata (version/timestamp/changeset/uid/user/visible)
    /// of a relation or way into a string map, skipping absent fields
    fn info_map(info: Option<&osm_pbf_iter::info::Info>) -> HashMap<String, String> {
        let mut map = HashMap::new();
        if let Some(info) = info {
            if let Some(version) = info.version {
                map.insert("version".to_string(), version.to_string());
            }
            // osm_pbf_iter gives milliseconds; keep the output in epoch seconds
            if let Some(timestamp) = info.timestamp {
                map.insert("timestamp".to_string(), (timestamp / 1000).to_string());
            }
            if let Some(changeset) = info.changeset {
                map.insert("changeset".to_string(), changeset.to_string());
            }
            if let Some(uid) = info.uid {
                map.insert("uid".to_string(), uid.to_string());
            }
            if let Some(user) = info.user {
                map.insert("user".to_string(), user.to_string());
            }
            if let Some(visible) = info.visible {
                map.insert("visible".to_string(), visible.to_string());
            }
        }
        map
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn relation_data(relation: &PbfRelation) -> RelationData {
        let mut rd = RelationData {
            id: relation.id,
            tags: Arc::new(
                relation
                    .tags()
                    .map(|t| (t.0.to_string(), t.1.to_string()))
                    .collect(),
            ),
            info: Arc::new(Self::info_map(relation.info.as_ref())),
            ways: Vec::new(),
            stops: Vec::new(),
            members: Vec::new(),
        };
        for (role, id, member_type) in relation.members() {
            rd.members.push(Member {
                osm_type: match member_type {
                    RelationMemberType::Node => OsmType::Node,
                    RelationMemberType::Way => OsmType::Way,
                    RelationMemberType::Relation => OsmType::Relation,
                },
                id,
                role: role.to_string(),
            });
            if member_type == RelationMemberType::Way {
                rd.ways.push((id, role.to_string()));
            }
            if member_type == RelationMemberType::Node {
                rd.stops.push((id, role.to_string()));
            }
        }
        rd
    }

    #[cfg(not(target_arch = "wasm32"))]
    /// Calls `each` with the nodes, the ways or the relations of a block, as `wanted`
    /// (one of its field numbers in a pbf `PrimitiveGroup`: `NODES`, `WAYS`, `RELATIONS`).
    /// Unlike `PrimitiveBlock::primitives` it does not decode the primitives of the other
    /// types, which is most of the time of a pass over the file.
    fn for_each_primitive<'a>(
        block: &'a PrimitiveBlock<'a>,
        data: &'a [u8],
        wanted: u32,
        mut each: impl FnMut(Primitive<'a>),
    ) {
        for group in MessageIter::new(data).tag::<ParseValue<'a>>(2) {
            for message in MessageIter::from(group) {
                match (wanted, message.tag) {
                    (NODES, NODES) => each(Primitive::Node(PbfNode::parse(block, *message.value))),
                    (NODES, DENSE_NODES) => {
                        // without their metadata: nothing reads it, and it takes as long to
                        // decode as the nodes themselves
                        DenseNodesParser::without_info(block, *message.value)
                            .for_each(|node| each(Primitive::Node(node)))
                    }
                    (WAYS, WAYS) => each(Primitive::Way(PbfWay::parse(block, *message.value))),
                    (RELATIONS, RELATIONS) => each(Primitive::Relation(PbfRelation::parse(
                        block,
                        *message.value,
                    ))),
                    _ => (),
                }
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    /// The types of primitives in a block, as bits: `1 << NODES`, `1 << WAYS`, `1 << RELATIONS`
    fn primitive_types(data: &[u8]) -> u8 {
        let groups = MessageIter::new(data).tag::<ParseValue>(2);
        groups
            .flat_map(MessageIter::from)
            .fold(0, |types, message| match message.tag {
                NODES | DENSE_NODES => types | 1 << NODES,
                WAYS | RELATIONS => types | 1 << message.tag,
                _ => types,
            })
    }

    #[cfg(not(target_arch = "wasm32"))]
    /// Streams `pbf_filename`, dispatching its blobs round-robin across `cpus` worker
    /// threads, except the ones whose position in the file is not `wanted`. Each worker
    /// folds the blobs it receives into a per-worker `S` (starting from `S::default()`) by
    /// calling `process` once per blob with its position and its decompressed bytes, and
    /// the per-worker states are returned for the caller to reduce.
    /// A blob that cannot be read is an error, whatever was read before it.
    /// `label` is only used for the progress line printed to stderr.
    fn collect_from_pbf<S, P>(
        label: &str,
        pbf_filename: &str,
        cpus: usize,
        wanted: impl Fn(usize) -> bool,
        process: P,
    ) -> io::Result<Vec<S>>
    where
        S: Default + Send + 'static,
        P: Fn(&mut S, usize, &[u8]) + Send + Sync + Clone + 'static,
    {
        progress!("START {} map, ", label);

        let f = File::open(pbf_filename)?;
        let blobs = Blobs::new(BufReader::new(f))?;

        let mut workers = Vec::with_capacity(cpus);
        for _ in 0..cpus {
            let (req_tx, req_rx) = sync_channel::<(usize, Blob)>(2);
            let (res_tx, res_rx) = sync_channel::<io::Result<S>>(0);
            workers.push((req_tx, res_rx));
            let process = process.clone();
            thread::spawn(move || {
                let mut state = Ok(S::default());
                while let Ok((position, blob)) = req_rx.recv() {
                    state = state.and_then(|mut state| {
                        process(&mut state, position, &blob::into_data(blob)?);
                        Ok(state)
                    });
                }
                // nobody waits for it after an error in the file or in another worker
                res_tx.send(state).ok();
            });
        }

        let mut w = 0;
        for (position, blob) in blobs.enumerate() {
            let blob = blob?;
            if !wanted(position) {
                continue;
            }
            let req_tx = &workers[w].0;
            w = (w + 1) % cpus;
            req_tx.send((position, blob)).unwrap();
        }

        progress!("reduce, ");

        // drop each request sender so its worker's recv loop ends, then collect its state
        let mut results = Vec::with_capacity(cpus);
        for (req_tx, res_rx) in workers.into_iter() {
            drop(req_tx);
            results.push(res_rx.recv().unwrap()?);
        }
        Ok(results)
    }

    /// the filters of the public transport v2 routes of `options.modes`
    fn ptv2_filters(options: &Options) -> String {
        format!("!route_master&route={}", options.modes.join(","))
    }

    /// creates internal cache by parsing public transport v2 from pbf file in the `pbf_filename` path, in parallel with `cpus` threads.
    /// `options.modes` are the `route=*` values loaded; the rest of `options` is what
    /// `get_public_transports` checks and converts
    pub fn new_ptv2(pbf_filename: &str, cpus: usize, options: &Options) -> io::Result<Self> {
        let mut parser = Self::open(pbf_filename, cpus, Self::ptv2_filters(options), true)?;
        parser.options = options.clone();
        Ok(parser)
    }

    /// creates internal cache by parsing administrative areas from pbf file in the `pbf_filename` path, in parallel with `cpus` threads
    pub fn new_aa(pbf_filename: &str, cpus: usize) -> io::Result<Self> {
        Self::new(
            pbf_filename,
            cpus,
            "name&admin_level&boundary=administrative".to_string(),
        )
    }

    /// creates internal cache by parsing the pbf file in the `pbf_filename` path, in parallel with `cpus` threads, filtering by tags in `filters`
    /// filters examples:
    /// "tag_key"
    ///     the relation must have the tag "tag_key"
    /// "tag_key=tag_value"
    ///     the relation must have the tag "tag_key" with value "tag_value"
    /// "tag_key=tag_value,tag_value2&tag_key2=tag_value3"
    ///     the relation must have the tag "tag_key" with value "tag_value" or "tag_value2" and the tag "tag_key2" with value "tag_value3"
    ///
    /// the file can also be OSM JSON or OSM XML, see `new_from_str`
    pub fn new(pbf_filename: &str, cpus: usize, filters: String) -> io::Result<Self> {
        Self::open(pbf_filename, cpus, filters, false)
    }

    /// `new`, loading what is linked to the relations as well when they are `ptv2` routes
    fn open(pbf_filename: &str, cpus: usize, filters: String, ptv2: bool) -> io::Result<Self> {
        let mut start = [0; 64];
        let read = ReadFull(File::open(pbf_filename)?).read(&mut start)?;
        if osm::is_text(&start[..read]) {
            let data = std::fs::read_to_string(pbf_filename)?;
            return Self::from_str(&data, cpus, filters, ptv2);
        }
        Self::new_from_pbf(pbf_filename, cpus, filters, ptv2)
    }

    #[cfg(target_arch = "wasm32")]
    fn new_from_pbf(
        _pbf_filename: &str,
        _cpus: usize,
        _filters: String,
        _ptv2: bool,
    ) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "pbf files are not supported in wasm",
        ))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn new_from_pbf(
        pbf_filename: &str,
        cpus: usize,
        filters: String,
        ptv2: bool,
    ) -> io::Result<Self> {
        let mut relations = Vec::new() as Vec<RelationData>;
        let mut ways = Vec::new() as Vec<WayData>;
        let mut relations_ways = FxHashMap::default() as FxHashMap<u64, WayData>;
        let mut nodes = FxHashMap::default() as FxHashMap<u64, NodeData>;
        let linked;
        let way_ids = Arc::new(RwLock::new(FxHashSet::default() as WayIdsSet));
        let mut node_ids = Vec::new() as Vec<u64>;
        // the second and third pass over the file only decompress the blobs they need
        let mut blob_types = Vec::new() as Vec<u8>;
        let filters_arc = Arc::new(Self::parse_filters(&filters));

        /*
            pbf relations collect
        */
        {
            let filters_local = filters_arc.clone();
            let worker_results = Self::collect_from_pbf(
                "Relations",
                pbf_filename,
                cpus,
                |_| true,
                move |state: &mut MessageRelations, position, data: &[u8]| {
                    let types = Self::primitive_types(data);
                    state.blob_types.push((position, types));
                    if types & 1 << RELATIONS == 0 {
                        return;
                    }
                    let primitive_block = PrimitiveBlock::parse(data);
                    Self::for_each_primitive(&primitive_block, data, RELATIONS, |primitive| {
                        if let Primitive::Relation(relation) = primitive {
                            if linked::kind(relation.tags(), ptv2).is_some() {
                                state.linked.push(Self::relation_data(&relation));
                            }
                            if ptv2 {
                                let is_route = relation.tags().any(|t| t == ("type", "route"));
                                let mode = relation.tags().find(|t| t.0 == "route");
                                let mode = mode.map_or("", |t| t.1).to_string();
                                let mode = is_route.then_some(mode);
                                state.route_modes.insert(relation.id, mode);
                            }
                            if Self::matches_conditions(|| relation.tags(), filters_local.as_ref())
                            {
                                let rd = Self::relation_data(&relation);
                                if !rd.ways.is_empty() {
                                    state.way_ids.extend(rd.ways.iter().map(|w| w.0));
                                    state.stop_ids.extend(rd.stops.iter().map(|s| s.0));
                                    state.relations.push(rd);
                                }
                            }
                        }
                    });
                },
            )?;

            // reduce / join all data from workers into one structure
            let mut way_ids_write = way_ids.write().unwrap();
            let mut candidates = Vec::new();
            let mut route_modes = FxHashMap::default();
            let blobs = worker_results.iter().map(|w| w.blob_types.len()).sum();
            blob_types.resize(blobs, 0);
            for worker_data in worker_results {
                for (position, types) in worker_data.blob_types {
                    blob_types[position] = types;
                }
                relations.extend(worker_data.relations);
                candidates.extend(worker_data.linked);
                route_modes.extend(worker_data.route_modes);
                node_ids.extend(worker_data.stop_ids);
                way_ids_write.extend(worker_data.way_ids);
            }
            relations.sort_by_key(|r| r.id);
            linked = Linked::new(&relations, candidates, route_modes);
            node_ids.extend(linked.node_ids());
            way_ids_write.extend(linked.way_ids());
            drop(way_ids_write);
            progress!("found {}\n", relations.len());
        }

        /*
            pbf ways collect
        */
        {
            let filters_local = filters_arc.clone();
            let way_ids_reader = way_ids.clone();
            let worker_results = Self::collect_from_pbf(
                "Ways",
                pbf_filename,
                cpus,
                |position| blob_types[position] & 1 << WAYS != 0,
                move |state: &mut MessageWays, _, data: &[u8]| {
                    let way_ids_read = way_ids_reader.read().unwrap();
                    let primitive_block = PrimitiveBlock::parse(data);
                    Self::for_each_primitive(&primitive_block, data, WAYS, |primitive| {
                        if let Primitive::Way(way) = primitive {
                            // relations_ways, collect ways that are part of relations previously found
                            if way_ids_read.contains(&way.id) {
                                state.node_ids.extend(way.refs().map(|id| id as u64));
                                state.relations_ways.insert(
                                    way.id,
                                    WayData {
                                        id: way.id,
                                        tags: Arc::new(
                                            way.tags()
                                                .map(|t| (t.0.to_string(), t.1.to_string()))
                                                .collect(),
                                        ),
                                        // only the stations have their metadata in the output
                                        info: Arc::new(
                                            if way.tags().any(|t| t == linked::STATION) {
                                                Self::info_map(way.info.as_ref())
                                            } else {
                                                HashMap::new()
                                            },
                                        ),
                                        nodes: way.refs().map(|id| id as u64).collect(),
                                    },
                                );
                            }
                            // ways, collect ways that are not part of relations previously found but conform to filters
                            if Self::matches_conditions(|| way.tags(), filters_local.as_ref()) {
                                let info = Self::info_map(way.info.as_ref());
                                let wd = WayData {
                                    id: way.id,
                                    tags: Arc::new(
                                        way.tags()
                                            .map(|t| (t.0.to_string(), t.1.to_string()))
                                            .collect(),
                                    ),
                                    info: Arc::new(info),
                                    nodes: way.refs().map(|id| id as u64).collect(),
                                };
                                if !wd.nodes.is_empty() {
                                    state.node_ids.extend(way.refs().map(|id| id as u64));
                                    state.ways.push(wd);
                                } else {
                                    // println!("WARNING: way has no nodes 'https://www.openstreetmap.org/way/{:?}'", way.id);
                                }
                            }
                        }
                    });
                },
            )?;

            // reduce / join all data from workers into one structure
            for worker_data in worker_results {
                ways.extend(worker_data.ways);
                relations_ways.extend(worker_data.relations_ways);
                node_ids.extend(worker_data.node_ids);
            }
            node_ids.sort_unstable();
            node_ids.dedup();
            ways.sort_by_key(|w| w.id);
            progress!(
                "found {} for relations +{} new\n",
                relations_ways.len(),
                ways.len()
            );
        }

        /*
            pbf nodes collect
        */
        {
            let node_ids = Arc::new(node_ids);
            nodes.reserve(node_ids.len());
            let worker_results = Self::collect_from_pbf(
                "Nodes",
                pbf_filename,
                cpus,
                |position| blob_types[position] & 1 << NODES != 0,
                move |state: &mut MessageNodes, _, data: &[u8]| {
                    let mut wanted = SortedIds::new(&node_ids);
                    let primitive_block = PrimitiveBlock::parse(data);
                    Self::for_each_primitive(&primitive_block, data, NODES, |primitive| {
                        if let Primitive::Node(node) = primitive {
                            if wanted.contains(node.id) {
                                state.nodes.insert(
                                    node.id,
                                    NodeData {
                                        // id: node.id,
                                        tags: Arc::new(
                                            node.tags
                                                .into_iter()
                                                .map(|t| (t.0.to_string(), t.1.to_string()))
                                                .collect(),
                                        ),
                                        lat: node.lat,
                                        lon: node.lon,
                                    },
                                );
                            }
                        }
                    });
                },
            )?;

            // reduce / join all data from workers into one structure
            for worker_data in worker_results {
                nodes.extend(worker_data.nodes);
            }
        }
        progress!("found {}\n", nodes.len());

        Ok(Parser {
            relations,
            relations_ways,
            ways,
            nodes,
            linked,
            options: Options::default(),
            cpus,
        })
    }

    /// Builds a vector in parallel with all the public transports: each one checked
    /// against PTv2 and converted to a linestring ("fixed" with workarounds), as the
    /// options given to `new_ptv2` say.
    /// It works in parallel using the same amount of threads that were configured on new()
    pub fn get_public_transports(&self) -> Vec<PublicTransport> {
        let options = self.options.clone();
        self.par_map(&move |r| {
            let checker = options
                .check
                .as_ref()
                .map(|check| checker::check(&r, check));
            let converted = options
                .convert
                .as_ref()
                .map(|convert| r.convert_with_order(&convert.workarounds));
            let (line, way_order, converter) = match converted {
                Some((line, way_order, report)) => (line, way_order, Some(report)),
                None => (Vec::new(), Vec::new(), None),
            };
            PublicTransport {
                id: r.id,
                tags: r.tags.clone(),
                info: r.info.clone(),
                stops: r.stops,
                geometry: line
                    .iter()
                    .map(|v| v.iter().map(|n| (n.lon, n.lat)).collect())
                    .collect(),
                checker,
                converter,
                way_order,
                route_master_ids: r.route_masters.iter().map(|m| m.id).collect(),
                stop_area_ids: r.stop_area_ids,
            }
        })
    }

    /// Iterates in parallel through the cache of public transports and
    /// offers the possibility to further process them with the `func` function being executed in parallel
    /// It works in parallel using the same amount of threads that were configured on new()
    pub fn par_map<R, F>(&self, func: &F) -> Vec<R>
    where
        F: Fn(Relation) -> R + Sync + Send + Clone + 'static,
        R: Send + 'static,
    {
        self.par_map_indexed(self.relations.len(), |index| {
            func(self.get_relation_at(index))
        })
    }

    /// Parallel scaffold shared by `par_map` (relations) and `get_areas` (ways):
    /// hands out indices `0..length` across the configured worker threads,
    /// applies `process` to each, and collects the results into a vector.
    fn par_map_indexed<R, P>(&self, length: usize, process: P) -> Vec<R>
    where
        P: Fn(usize) -> R + Sync + Send + Clone,
        R: Send,
    {
        let cpus = self.cpus;
        // no threads for one cpu: wasm has none to spawn
        if cpus <= 1 {
            return (0..length).map(process).collect();
        }
        let mut workers = Vec::with_capacity(cpus);
        let index = Arc::new(AtomicUsize::new(0));
        crossbeam::scope(|s| {
            for _ in 0..cpus {
                let (res_tx, res_rx) = sync_channel(200);
                workers.push(res_rx);
                let index_local = index.clone();
                let process = process.clone();
                s.spawn(move |_| loop {
                    let index = index_local.fetch_add(1, Ordering::SeqCst);
                    if index >= length {
                        break;
                    }
                    let processed = process(index);
                    res_tx.send((index, processed)).unwrap();
                });
            }

            // reduce / join all data from workers into one structure, in input order
            let mut results: Vec<Option<R>> = (0..length).map(|_| None).collect();
            let mut errors = 0;
            while errors < cpus {
                errors = 0;
                for res_rx in workers.iter() {
                    match res_rx.recv() {
                        Ok((index, worker_data)) => results[index] = Some(worker_data),
                        Err(_) => errors += 1,
                    };
                }
            }
            results.into_iter().map(|r| r.unwrap()).collect()
        })
        .unwrap()
    }

    /// node polygons -> (lon, lat) polygons
    fn lonlat_polygons(polygons: Vec<Vec<Vec<Node>>>) -> Vec<Vec<Vec<(f64, f64)>>> {
        polygons
            .into_iter()
            .map(|rings| {
                rings
                    .into_iter()
                    .map(|ring| ring.into_iter().map(|n| (n.lon, n.lat)).collect())
                    .collect()
            })
            .collect()
    }

    /// Builds a vector in parallel with all the areas (multipolygons) normalized and "fixed":
    /// the relations matching the filter (outer/inner member rings) plus the closed ways
    /// matching it. It works in parallel using the same amount of threads that were configured on new()
    pub fn get_areas(&self, gap: f64) -> Vec<Area> {
        let relations_ways = self.par_map(&move |r| {
            let (f, s) = r.polygons(gap);
            Area {
                id: r.id,
                id_type: 'r',
                tags: r.tags,
                info: r.info,
                geometry: Self::lonlat_polygons(f),
                parse_status: s,
            }
        });

        // iterates over all ways and creates a vector of areas
        let areas_ways = self.par_map_indexed(self.ways.len(), |index| {
            let way = self.get_way_at(index);
            let (f, s) = way.polygons(gap);
            Area {
                id: way.id,
                id_type: 'w',
                tags: way.tags,
                info: way.info,
                geometry: Self::lonlat_polygons(f),
                parse_status: s,
            }
        });

        // returns relations_ways + areas_ways
        relations_ways.into_iter().chain(areas_ways).collect()
    }

    /// Builds the Relation from the provided osm_id `id`, or `None` if no relation with that id was parsed
    pub fn get_relation_from_id(&self, id: u64) -> Option<Relation> {
        let rel = self.relations.iter().find(|rel| rel.id == id)?;
        Some(self.get_relation_from(rel))
    }

    /// Builds the Nodes for the given ids that exist in the internal cache, preserving order
    fn build_nodes(&self, ids: &[u64]) -> Vec<Node> {
        ids.iter()
            .filter_map(|nid| self.build_node(*nid, String::new()))
            .collect()
    }

    /// Builds the Nodes for the given (id, member role) pairs that exist in the internal cache, preserving order
    fn build_member_nodes(&self, members: &[(u64, String)]) -> Vec<Node> {
        members
            .iter()
            .filter_map(|(nid, role)| self.build_node(*nid, role.clone()))
            .collect()
    }

    fn build_node(&self, id: u64, role: String) -> Option<Node> {
        self.nodes.get(&id).map(|node| Node {
            id,
            tags: node.tags.clone(),
            lat: node.lat,
            lon: node.lon,
            role,
        })
    }

    /// Builds the Relation providing relationdata internal cache
    fn get_relation_from(&self, relation_data: &RelationData) -> Relation {
        let masters = self.linked.masters_of(relation_data.id);
        Relation {
            id: relation_data.id,
            tags: relation_data.tags.clone(),
            info: relation_data.info.clone(),
            ways: relation_data
                .ways
                .iter()
                .filter(|(wid, _)| self.relations_ways.contains_key(wid))
                .map(|(wid, role)| Way {
                    id: *wid,
                    tags: self.relations_ways[wid].tags.clone(),
                    info: self.relations_ways[wid].info.clone(),
                    nodes: self.build_nodes(&self.relations_ways[wid].nodes),
                    role: role.clone(),
                })
                .collect(),
            stops: self.build_member_nodes(&relation_data.stops),
            members: relation_data.members.clone(),
            in_route_master: !masters.is_empty(),
            route_masters: masters,
            stop_area_ids: self.linked.stop_areas_of(relation_data.id),
        }
    }

    /// Builds the Way providing waydata internal cache
    fn get_way_from(&self, way_data: &WayData) -> Way {
        Way {
            id: way_data.id,
            tags: way_data.tags.clone(),
            info: way_data.info.clone(),
            nodes: self.build_nodes(&way_data.nodes),
            role: String::new(),
        }
    }

    /// Builds the Relation at position `index` in the internal cache
    pub fn get_relation_at(&self, index: usize) -> Relation {
        let rel = &self.relations[index];
        self.get_relation_from(rel)
    }

    /// Builds the Way at position `index` in the internal cache
    pub fn get_way_at(&self, index: usize) -> Way {
        let way = &self.ways[index];
        self.get_way_from(way)
    }

    /// Returns a sequential iterator that returns a Relation on each turn
    pub fn iter(self) -> ParserRelationIterator {
        ParserRelationIterator {
            data: self,
            index: 0,
        }
    }
}

impl fmt::Debug for Parser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Preparing to print")?;
        let mut count = 0;
        for relation in self.relations.clone() {
            count += 1;
            let ways_count = relation.ways.len();
            let stops_count = relation.stops.len();
            let nodes_count: usize = relation
                .ways
                .iter()
                .map(|(wid, _)| match self.relations_ways.get(wid) {
                    Some(way) => way.nodes.len(),
                    None => 0,
                })
                .sum();
            writeln!(
                f,
                "{:?}: ways {:?}, stops {:?}, nodes {:?}, {:?}",
                relation.id,
                ways_count,
                stops_count,
                nodes_count,
                relation.tags.get("name").map(String::as_str).unwrap_or("")
            )?;
        }
        writeln!(f, "\nFound {:?} relations", count)?;
        Ok(())
    }
}

impl Iterator for ParserRelationIterator {
    type Item = Relation;

    fn next(&mut self) -> Option<Relation> {
        if self.index >= self.data.relations.len() {
            None
        } else {
            let relation = self.data.get_relation_at(self.index);
            self.index += 1usize;
            Some(relation)
        }
    }
}

impl IntoIterator for Parser {
    type Item = Relation;
    type IntoIter = ParserRelationIterator;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(filter: &str, tags: &[(&str, &str)]) -> bool {
        let conditions = Parser::parse_filters(filter);
        Parser::matches_conditions(|| tags.iter().copied(), &conditions)
    }

    #[test]
    fn sorted_ids_are_found_in_any_order() {
        let ids: Vec<u64> = (0..200).map(|i| i * i + 3).collect();
        let mut asked: Vec<u64> = (0..40_100).collect();
        asked.extend((0..40_100).rev().step_by(7));
        asked.extend([5, 39_604, 3, 3, 0, u64::MAX, 4, 12]);
        let mut sorted = SortedIds::new(&ids);
        for id in asked {
            assert_eq!(sorted.contains(id), ids.contains(&id), "{}", id);
        }
        assert!(!SortedIds::new(&[]).contains(1));
    }

    #[test]
    fn filters() {
        let tags = [("name", "bar"), ("level", "2")];
        for filter in [
            "name",
            "!ref",
            "level=1,2",
            "name=!foo",
            "!name=foo",
            "!name=foo,baz",
            "!ref=foo",
            "name&!ref&!level=3",
        ] {
            assert!(matches(filter, &tags), "{}", filter);
        }
        for filter in [
            "ref",
            "!name",
            "level=1,3",
            "name=!bar",
            "ref=!foo",
            "!name=bar",
            "!name=foo,bar",
            "level&!name",
        ] {
            assert!(!matches(filter, &tags), "{}", filter);
        }
    }
}
