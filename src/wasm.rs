//! The JavaScript API of the wasm build, see the README
use wasm_bindgen::prelude::*;

use crate::{Options, Parser};

/// Checks and converts the public transport routes of `data`, the text of an OSM JSON
/// or OSM XML document. `options` is the JSON text of the options, as in the file of
/// `--config`; an empty string for the defaults.
/// Returns the JSON text of an array with the GeoJSON of each route, as `--filter-ptv2` prints
#[wasm_bindgen]
pub fn ptv2(data: &str, options: &str) -> Result<String, JsError> {
    let options = if options.trim().is_empty() {
        Options::default()
    } else {
        Options::from_json(options).map_err(|e| JsError::new(&e))?
    };
    let parser = Parser::new_ptv2_from_str(data, 1, &options)?;
    let routes = parser.get_public_transports();
    let routes: Vec<String> = routes.iter().map(|pt| pt.to_geojson()).collect();
    Ok(format!("[{}]", routes.join(",")))
}
