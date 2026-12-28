//! How a `PublicTransportSet` is written: its layout and its format
use std::io::{self, Write};

use serde_json::{json, Value};

use super::relation::{Area, PublicTransportSet};

/// How the objects of a `PublicTransportSet` are laid out
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// an object with one array for each kind of object
    #[default]
    Grouped,
    /// one array of all the objects, each with its `kind`
    Flat,
}

/// The format a `PublicTransportSet` is written in
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Json,
    /// one object with its `kind` in each line, whatever the layout
    Ndjson,
    MessagePack,
    /// a database file with one table for each kind of object, whatever the layout
    Sqlite,
}

impl std::str::FromStr for Layout {
    type Err = String;

    fn from_str(layout: &str) -> Result<Self, String> {
        match layout {
            "grouped" => Ok(Layout::Grouped),
            "flat" => Ok(Layout::Flat),
            other => Err(format!("unknown layout \"{other}\": it is grouped or flat")),
        }
    }
}

impl std::str::FromStr for Format {
    type Err = String;

    fn from_str(format: &str) -> Result<Self, String> {
        match format {
            "json" => Ok(Format::Json),
            "ndjson" => Ok(Format::Ndjson),
            "msgpack" => Ok(Format::MessagePack),
            "sqlite" => Ok(Format::Sqlite),
            other => Err(format!(
                "unknown format \"{other}\": it is json, ndjson, msgpack or sqlite"
            )),
        }
    }
}

/// the name of each kind of object when grouped, and its `kind` when flat
const KINDS: [(&str, &str); 5] = [
    ("routes", "route"),
    ("route_masters", "route_master"),
    ("stop_areas", "stop_area"),
    ("stations", "station"),
    ("stop_area_groups", "stop_area_group"),
];

fn invalid_input(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// Calls `write` with what `encode` gives for each index in `0..length`, in order. Encoding
/// takes longer than checking and converting: it is done by `cpus` threads, in batches for
/// the output to start soon and never to be all in memory
fn encode_in_order<T: Send>(
    length: usize,
    cpus: usize,
    encode: impl Fn(usize) -> T + Sync,
    mut write: impl FnMut(T) -> io::Result<()>,
) -> io::Result<()> {
    if cpus <= 1 {
        // no threads for one cpu: wasm has none to spawn
        return (0..length).try_for_each(|index| write(encode(index)));
    }
    let encode = &encode;
    let indexes: Vec<usize> = (0..length).collect();
    for batch in indexes.chunks(cpus * 8) {
        let encoded: Vec<T> = std::thread::scope(|scope| {
            let threads: Vec<_> = batch
                .chunks(8)
                .map(|chunk| {
                    scope.spawn(move || chunk.iter().map(|i| encode(*i)).collect::<Vec<_>>())
                })
                .collect();
            let encoded = threads.into_iter().flat_map(|t| t.join().unwrap());
            encoded.collect()
        });
        encoded.into_iter().try_for_each(&mut write)?;
    }
    Ok(())
}

/// Writes the areas that could be put together to `out`, as a JSON array of GeoJSON
/// features, encoding with `cpus` threads
pub fn write_areas<W: Write>(out: &mut W, areas: &[Area], cpus: usize) -> io::Result<()> {
    let areas: Vec<&Area> = areas.iter().filter(|a| !a.geometry.is_empty()).collect();
    writeln!(out, "[")?;
    let mut first = true;
    let encode = |index: usize| areas[index].to_geojson();
    encode_in_order(areas.len(), cpus, encode, |json| {
        let comma = if first { "" } else { ",\n" };
        first = false;
        write!(out, "{comma}  {json}")
    })?;
    writeln!(out, "\n]")
}

fn with_kind(mut json: Value, kind: &str) -> Value {
    json["kind"] = json!(kind);
    json
}

impl PublicTransportSet {
    fn len(&self, group: usize) -> usize {
        match group {
            0 => self.routes.len(),
            1 => self.route_masters.len(),
            2 => self.stop_areas.len(),
            3 => self.stations.len(),
            _ => self.stop_area_groups.len(),
        }
    }

    /// the object at `index` of the group `group` of `KINDS`
    fn value(&self, group: usize, index: usize) -> Value {
        match group {
            0 => self.routes[index].to_json_value(),
            1 => self.route_masters[index].to_json_value(),
            2 => self.stop_areas[index].to_json_value(),
            3 => self.stations[index].to_json_value(),
            _ => self.stop_area_groups[index].to_json_value(),
        }
    }

    /// Calls `write` with the objects of the group `group`, in order, each one encoded by
    /// `encode`: see `encode_in_order`
    fn encoded<T: Send>(
        &self,
        group: usize,
        cpus: usize,
        encode: &(impl Fn(Value) -> T + Sync),
        write: impl FnMut(T) -> io::Result<()>,
    ) -> io::Result<()> {
        let encode = |index| encode(self.value(group, index));
        encode_in_order(self.len(group), cpus, encode, write)
    }

    /// Writes the set to `out` in `layout` and `format`, encoding with `cpus` threads.
    /// `Format::Sqlite` is not written to a stream: see `write_sqlite`
    pub fn write<W: Write>(
        &self,
        out: &mut W,
        layout: Layout,
        format: Format,
        cpus: usize,
    ) -> io::Result<()> {
        match (format, layout) {
            (Format::Json, Layout::Grouped) => {
                write!(out, "{{")?;
                for (group, (name, _)) in KINDS.iter().enumerate() {
                    let comma = if group == 0 { "" } else { "," };
                    write!(out, "{comma}\n  \"{name}\": [")?;
                    let mut first = true;
                    self.encoded(group, cpus, &|v| v.to_string(), |json| {
                        let comma = if first { "" } else { "," };
                        first = false;
                        write!(out, "{comma}\n    {json}")
                    })?;
                    write!(out, "{}]", if first { "" } else { "\n  " })?;
                }
                writeln!(out, "\n}}")
            }
            (Format::Json, Layout::Flat) => {
                write!(out, "[")?;
                let mut first = true;
                for (group, (_, kind)) in KINDS.iter().enumerate() {
                    let encode = |v| with_kind(v, kind).to_string();
                    self.encoded(group, cpus, &encode, |json| {
                        let comma = if first { "" } else { "," };
                        first = false;
                        write!(out, "{comma}\n  {json}")
                    })?;
                }
                writeln!(out, "\n]")
            }
            (Format::Ndjson, _) => {
                for (group, (_, kind)) in KINDS.iter().enumerate() {
                    let encode = |v| with_kind(v, kind).to_string();
                    self.encoded(group, cpus, &encode, |json| writeln!(out, "{json}"))?;
                }
                Ok(())
            }
            (Format::MessagePack, layout) => {
                let grouped = layout == Layout::Grouped;
                let error = |e: rmp::encode::ValueWriteError| io::Error::from(e);
                if grouped {
                    rmp::encode::write_map_len(out, KINDS.len() as u32).map_err(error)?;
                }
                for (group, (name, kind)) in KINDS.iter().enumerate() {
                    if grouped {
                        rmp::encode::write_str(out, name).map_err(error)?;
                        rmp::encode::write_array_len(out, self.len(group) as u32).map_err(error)?;
                    }
                    let encode = |v| {
                        let value = if grouped { v } else { with_kind(v, kind) };
                        // a JSON value is always a MessagePack value
                        rmp_serde::to_vec(&value).unwrap()
                    };
                    self.encoded(group, cpus, &encode, |bytes| out.write_all(&bytes))?;
                }
                Ok(())
            }
            (Format::Sqlite, _) => Err(invalid_input(
                "sqlite is written to a file, not to a stream",
            )),
        }
    }

    /// The set as text, in `layout` and `format`: `Format::Json` or `Format::Ndjson`
    pub fn to_text(&self, layout: Layout, format: Format) -> io::Result<String> {
        if !matches!(format, Format::Json | Format::Ndjson) {
            return Err(invalid_input("only json and ndjson are text"));
        }
        let mut out = Vec::new();
        self.write(&mut out, layout, format, 1)?;
        // serde_json writes utf-8
        Ok(String::from_utf8(out).unwrap())
    }

    /// The set as MessagePack: one map when `layout` is grouped, one object after the
    /// other when it is flat
    pub fn to_msgpack(&self, layout: Layout) -> Vec<u8> {
        let mut out = Vec::new();
        // writing to a vector does not fail
        self.write(&mut out, layout, Format::MessagePack, 1)
            .unwrap();
        out
    }
}
