//! OSM JSON (Overpass, OSM API `.json`) and OSM XML (OSM API, JOSM) input: the whole
//! text is read into memory, so it is meant for extracts much smaller than a pbf.
use std::collections::HashMap;
use std::convert::TryFrom;
use std::io;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::Value;

use super::linked::{self, Linked};
use super::options::Options;
use super::relation::Member;
use super::report::OsmType;
use super::{NodeData, Parser, RelationData, WayData};

#[derive(Default)]
struct Elements {
    nodes: FxHashMap<u64, NodeData>,
    ways: Vec<WayData>,
    relations: Vec<RelationData>,
}

pub(super) fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// whether `start`, the beginning of an input, is OSM JSON or OSM XML and not a pbf
pub(super) fn is_text(start: &[u8]) -> bool {
    let start = start.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(start);
    matches!(
        start.iter().find(|b| !b.is_ascii_whitespace()),
        Some(b'{') | Some(b'<')
    )
}

/// osm ids are unsigned here: the negative ids editors give to unsaved elements are rejected
fn parse_id(id: i64) -> io::Result<u64> {
    u64::try_from(id).map_err(|_| invalid(format!("negative element id {}", id)))
}

/// degrees as a pbf gives them: at the 1e-7 precision of osm, and the very same float,
/// so that a document gives the same result whatever its format
fn coordinate(degrees: f64) -> f64 {
    1e-9 * (100 * (degrees * 1e7).round() as i64) as f64
}

fn parse_type(osm_type: &str) -> io::Result<OsmType> {
    match osm_type {
        "node" => Ok(OsmType::Node),
        "way" => Ok(OsmType::Way),
        "relation" => Ok(OsmType::Relation),
        other => Err(invalid(format!("unknown element type \"{}\"", other))),
    }
}

/// "2020-01-02T03:04:05Z" -> seconds since the epoch, as the pbf gives it
fn epoch_seconds(timestamp: &str) -> Option<i64> {
    let number = |range: std::ops::Range<usize>| timestamp.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    // days since 1970-01-01 of a gregorian date
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// the osm metadata of an element, with the keys and values `Parser::info_map` gives.
/// `get` returns the attribute of that name as text
fn info_map<F: Fn(&str) -> Option<String>>(get: F) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for key in ["version", "changeset", "uid", "user", "visible"] {
        if let Some(value) = get(key) {
            map.insert(key.to_string(), value);
        }
    }
    if let Some(seconds) = get("timestamp").and_then(|t| epoch_seconds(&t)) {
        map.insert("timestamp".to_string(), seconds.to_string());
    }
    map
}

fn relation_data(
    id: u64,
    tags: HashMap<String, String>,
    info: HashMap<String, String>,
    members: Vec<Member>,
) -> RelationData {
    let of_type = |osm_type: OsmType| {
        members
            .iter()
            .filter(|m| m.osm_type == osm_type)
            .map(|m| (m.id, m.role.clone()))
            .collect()
    };
    RelationData {
        id,
        tags: Arc::new(tags),
        info: Arc::new(info),
        ways: of_type(OsmType::Way),
        stops: of_type(OsmType::Node),
        members,
    }
}

fn json_id(value: Option<&Value>, what: &str) -> io::Result<u64> {
    match value.and_then(Value::as_i64) {
        Some(id) => parse_id(id),
        None => Err(invalid(format!("{} is not an integer", what))),
    }
}

fn json_str<'a>(value: Option<&'a Value>, what: &str) -> io::Result<&'a str> {
    value
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(format!("{} is not a string", what)))
}

fn json_array<'a>(value: Option<&'a Value>, what: &str) -> io::Result<&'a [Value]> {
    match value {
        None => Ok(&[]),
        Some(Value::Array(array)) => Ok(array),
        Some(_) => Err(invalid(format!("{} is not an array", what))),
    }
}

fn from_json(data: &str) -> io::Result<Elements> {
    let root: Value = serde_json::from_str(data).map_err(|e| invalid(e.to_string()))?;
    let Some(Value::Array(list)) = root.get("elements") else {
        return Err(invalid("no \"elements\" array".to_string()));
    };
    let mut elements = Elements::default();
    for element in list {
        let osm_type = parse_type(json_str(element.get("type"), "the type of an element")?)?;
        let id = json_id(element.get("id"), "the id of an element")?;
        let mut tags = HashMap::new();
        if let Some(Value::Object(object)) = element.get("tags") {
            for (key, value) in object {
                let value = json_str(Some(value), "the value of a tag")?;
                tags.insert(key.clone(), value.to_string());
            }
        }
        let info = || {
            info_map(|key| match element.get(key)? {
                Value::String(text) => Some(text.clone()),
                Value::Null => None,
                other => Some(other.to_string()),
            })
        };
        match osm_type {
            OsmType::Node => {
                let degrees = |key: &str| {
                    element
                        .get(key)
                        .and_then(Value::as_f64)
                        .ok_or_else(|| invalid(format!("node {} has no {}", id, key)))
                };
                let node = NodeData {
                    lat: coordinate(degrees("lat")?),
                    lon: coordinate(degrees("lon")?),
                    tags: Arc::new(tags),
                };
                elements.nodes.insert(id, node);
            }
            OsmType::Way => {
                let nodes = json_array(element.get("nodes"), "the nodes of a way")?
                    .iter()
                    .map(|node| json_id(Some(node), "a node of a way"))
                    .collect::<io::Result<_>>()?;
                elements.ways.push(WayData {
                    id,
                    tags: Arc::new(tags),
                    info: Arc::new(info()),
                    nodes,
                });
            }
            OsmType::Relation => {
                let members = json_array(element.get("members"), "the members of a relation")?
                    .iter()
                    .map(|member| {
                        Ok(Member {
                            osm_type: parse_type(json_str(
                                member.get("type"),
                                "the type of a member",
                            )?)?,
                            id: json_id(member.get("ref"), "the ref of a member")?,
                            role: match member.get("role") {
                                None => String::new(),
                                role => json_str(role, "the role of a member")?.to_string(),
                            },
                        })
                    })
                    .collect::<io::Result<_>>()?;
                elements
                    .relations
                    .push(relation_data(id, tags, info(), members));
            }
        }
    }
    Ok(elements)
}

fn xml_attribute<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> io::Result<&'a str> {
    node.attribute(name)
        .ok_or_else(|| invalid(format!("<{}> has no {}", node.tag_name().name(), name)))
}

fn xml_number<T: std::str::FromStr>(node: roxmltree::Node, name: &str) -> io::Result<T> {
    let text = xml_attribute(node, name)?;
    text.parse().map_err(|_| {
        invalid(format!(
            "{} \"{}\" of <{}> is not a number",
            name,
            text,
            node.tag_name().name()
        ))
    })
}

fn from_xml(data: &str) -> io::Result<Elements> {
    let document = roxmltree::Document::parse(data).map_err(|e| invalid(e.to_string()))?;
    let mut elements = Elements::default();
    // JOSM keeps the elements deleted in an unsaved edit, marked with action="delete"
    let existing = |node: &roxmltree::Node| node.attribute("action") != Some("delete");
    for element in document.root_element().children().filter(existing) {
        let Ok(osm_type) = parse_type(element.tag_name().name()) else {
            continue; // <bounds>, <note>, text...
        };
        let id = parse_id(xml_number(element, "id")?)?;
        let children =
            |name: &'static str| element.children().filter(move |c| c.has_tag_name(name));
        let mut tags = HashMap::new();
        for tag in children("tag") {
            tags.insert(
                xml_attribute(tag, "k")?.to_string(),
                xml_attribute(tag, "v")?.to_string(),
            );
        }
        let info = || info_map(|key| element.attribute(key).map(str::to_string));
        match osm_type {
            OsmType::Node => {
                let node = NodeData {
                    lat: coordinate(xml_number(element, "lat")?),
                    lon: coordinate(xml_number(element, "lon")?),
                    tags: Arc::new(tags),
                };
                elements.nodes.insert(id, node);
            }
            OsmType::Way => {
                let nodes = children("nd")
                    .map(|nd| parse_id(xml_number(nd, "ref")?))
                    .collect::<io::Result<_>>()?;
                elements.ways.push(WayData {
                    id,
                    tags: Arc::new(tags),
                    info: Arc::new(info()),
                    nodes,
                });
            }
            OsmType::Relation => {
                let members = children("member")
                    .map(|member| {
                        Ok(Member {
                            osm_type: parse_type(xml_attribute(member, "type")?)?,
                            id: parse_id(xml_number(member, "ref")?)?,
                            role: member.attribute("role").unwrap_or("").to_string(),
                        })
                    })
                    .collect::<io::Result<_>>()?;
                elements
                    .relations
                    .push(relation_data(id, tags, info(), members));
            }
        }
    }
    Ok(elements)
}

fn tags_of(tags: &HashMap<String, String>) -> impl Iterator<Item = (&str, &str)> {
    tags.iter().map(|(k, v)| (k.as_str(), v.as_str()))
}

impl Parser {
    /// like `new`, from the text of an OSM JSON or OSM XML document instead of the path of a file
    pub fn new_from_str(data: &str, cpus: usize, filters: String) -> io::Result<Self> {
        Self::from_str(data, cpus, filters, false)
    }

    /// `new_from_str`, loading what is linked to the relations as well when they are
    /// `ptv2` routes
    pub(super) fn from_str(
        data: &str,
        cpus: usize,
        filters: String,
        ptv2: bool,
    ) -> io::Result<Self> {
        let Elements {
            mut nodes,
            mut ways,
            mut relations,
        } = if data
            .trim_start_matches('\u{feff}')
            .trim_start()
            .starts_with('<')
        {
            from_xml(data)?
        } else {
            from_json(data)?
        };
        let conditions = Self::parse_filters(&filters);

        let is_linked = |r: &&RelationData| linked::kind(tags_of(&r.tags), ptv2).is_some();
        let candidates: Vec<RelationData> = relations.iter().filter(is_linked).cloned().collect();
        let is_route = |r: &RelationData| r.tags.get("type").is_some_and(|t| t == "route");
        let mode = |r: &RelationData| r.tags.get("route").cloned().unwrap_or_default();
        let route_modes = relations.iter().filter(|_| ptv2);
        let route_modes = route_modes
            .map(|r| (r.id, is_route(r).then(|| mode(r))))
            .collect();
        relations.retain(|r| {
            !r.ways.is_empty() && Self::matches_conditions(|| tags_of(&r.tags), &conditions)
        });
        relations.sort_by_key(|r| r.id);
        let linked = Linked::new(&relations, candidates, route_modes);

        // as from a pbf: the ways of the relations found, without their metadata, apart
        // from the ways that match the filters themselves
        let way_ids: FxHashSet<u64> = relations
            .iter()
            .flat_map(|r| r.ways.iter().map(|(id, _)| *id))
            .chain(linked.way_ids())
            .collect();
        let mut relations_ways = FxHashMap::default();
        for way in ways.iter().filter(|w| way_ids.contains(&w.id)) {
            let mut way = way.clone();
            if !linked::keeps_info(&way.tags) {
                way.info = Arc::new(HashMap::new());
            }
            relations_ways.insert(way.id, way);
        }
        ways.retain(|w| {
            !w.nodes.is_empty() && Self::matches_conditions(|| tags_of(&w.tags), &conditions)
        });
        ways.sort_by_key(|w| w.id);

        let node_ids: FxHashSet<u64> = relations
            .iter()
            .flat_map(|r| r.stops.iter().map(|(id, _)| *id))
            .chain(linked.node_ids())
            .chain(
                relations_ways
                    .values()
                    .flat_map(|w| w.nodes.iter().copied()),
            )
            .chain(ways.iter().flat_map(|w| w.nodes.iter().copied()))
            .collect();
        nodes.retain(|id, _| node_ids.contains(id));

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

    /// like `new_ptv2`, from the text of an OSM JSON or OSM XML document instead of the path of a file
    pub fn new_ptv2_from_str(data: &str, cpus: usize, options: &Options) -> io::Result<Self> {
        let mut parser = Self::from_str(data, cpus, Self::ptv2_filters(options), true)?;
        parser.options = options.clone();
        Ok(parser)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_seconds_since_the_epoch() {
        assert_eq!(epoch_seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(epoch_seconds("2000-02-29T12:00:00Z"), Some(951_825_600));
        assert_eq!(epoch_seconds("2024-03-01T00:00:01Z"), Some(1_709_251_201));
        assert_eq!(epoch_seconds("yesterday"), None);
    }

    #[test]
    fn text_is_told_from_pbf_by_its_first_character() {
        assert!(is_text(b"\n  {\"elements\": []}"));
        assert!(is_text(b"\xEF\xBB\xBF<?xml version='1.0'?>"));
        assert!(!is_text(b"\x00\x00\x00\x0d\x0a\x09OSMHeader"));
        assert!(!is_text(b""));
    }

    #[test]
    fn broken_documents_are_errors() {
        let error = |data: &str| {
            Parser::new_from_str(data, 1, String::new())
                .unwrap_err()
                .to_string()
        };
        assert_eq!(error("{}"), "no \"elements\" array");
        assert_eq!(
            error(r#"{"elements": [{"type": "node", "id": -1, "lat": 0, "lon": 0}]}"#),
            "negative element id -1"
        );
        assert_eq!(
            error(r#"{"elements": [{"type": "node", "id": 1, "lat": 0}]}"#),
            "node 1 has no lon"
        );
        assert_eq!(
            error(r#"{"elements": [{"type": "area", "id": 1}]}"#),
            "unknown element type \"area\""
        );
        assert_eq!(
            error("<osm><node id='1' lat='0'/></osm>"),
            "<node> has no lon"
        );
        assert_eq!(
            error("<osm><way id='1'><nd ref='x'/></way></osm>"),
            "ref \"x\" of <nd> is not a number"
        );
        assert!(Parser::new_from_str("<osm>", 1, String::new()).is_err());
    }

    #[test]
    fn elements_deleted_in_josm_are_left_out() {
        let parser = Parser::new_from_str(
            "<osm>
               <node id='1' lat='0' lon='0'/>
               <node id='2' lat='0' lon='1'/>
               <node id='3' lat='1' lon='1'/>
               <way id='10'><nd ref='1'/><nd ref='2'/><nd ref='3'/><nd ref='1'/><tag k='natural' v='beach'/></way>
               <way id='11' action='delete'><nd ref='1'/><nd ref='2'/><nd ref='3'/><nd ref='1'/><tag k='natural' v='beach'/></way>
             </osm>",
            1,
            "natural=beach".to_string(),
        )
        .unwrap();
        let ids: Vec<u64> = parser.get_areas(150.0).iter().map(|a| a.id).collect();
        assert_eq!(ids, [10]);
    }
}
