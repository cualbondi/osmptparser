//! The JavaScript API of the wasm build, see the README
use wasm_bindgen::prelude::*;

use crate::{Options, Parser, PublicTransportSet};

fn set(data: &str, options: &str) -> Result<(PublicTransportSet, Options), JsError> {
    let options = if options.trim().is_empty() {
        Options::default()
    } else {
        Options::from_json(options).map_err(|e| JsError::new(&e))?
    };
    let parser = Parser::new_ptv2_from_str(data, 1, &options)?;
    Ok((parser.get_public_transport_set(), options))
}

/// Checks and converts the public transport routes of `data`, the text of an OSM JSON
/// or OSM XML document, with what is linked to them: route masters, stop areas, stations
/// and stop area groups. `options` is the JSON text of the options, as in the file of
/// `--config`; an empty string for the defaults.
/// Returns the text `--filter-ptv2` prints: JSON, or NDJSON when `format` is `ndjson`
#[wasm_bindgen]
pub fn ptv2(data: &str, options: &str) -> Result<String, JsError> {
    let (set, options) = set(data, options)?;
    Ok(set.to_text(options.layout, options.format)?)
}

/// Like `ptv2`, as MessagePack whatever `format` is
#[wasm_bindgen]
pub fn ptv2_msgpack(data: &str, options: &str) -> Result<Vec<u8>, JsError> {
    let (set, options) = set(data, options)?;
    Ok(set.to_msgpack(options.layout))
}
