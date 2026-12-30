use serde_json::{Map, Value};
use std::collections::HashSet;

use super::checker::CHECKS;
use super::output::{Format, Layout};

/// `route=*` values loaded when `modes` is not given
pub const DEFAULT_MODES: [&str; 7] = [
    "bus",
    "tram",
    "train",
    "subway",
    "light_rail",
    "monorail",
    "trolleybus",
];

/// What `Parser::new_ptv2` loads and what `Parser::get_public_transports` reports.
///
/// Read from JSON with [`Options::from_json`] (or `serde_json::from_str`). At every level a
/// key that is omitted or `true` means "on, with defaults", an object means "on, these keys
/// override the defaults" and `false` means "off". Unknown keys are an error.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// `route=*` values of the relations to load
    pub modes: Vec<String>,
    /// PTv2 checker, `None` when switched off
    pub check: Option<CheckOptions>,
    /// converter (relation to linestring), `None` when switched off
    pub convert: Option<ConvertOptions>,
    /// how the objects of the output are laid out
    pub layout: Layout,
    /// the format of the output
    pub format: Format,
}

/// Options of the PTv2 checker
#[derive(Clone, Debug, PartialEq)]
pub struct CheckOptions {
    /// ids of the checks that are switched off
    pub disabled: HashSet<String>,
    /// `strict_2011`: judge by the 2011 PTv2 proposal alone, without what `ptv2-drift.md` relaxes
    pub strict_2011: bool,
    /// `stops_near_route.max_distance_m`
    pub stops_near_route_max_distance_m: f64,
    /// `stop_platform_pairs_near.max_distance_m`
    pub stop_platform_pairs_near_max_distance_m: f64,
    /// `ways_end_near_platforms.max_distance_m`
    pub ways_end_near_platforms_max_distance_m: f64,
    /// `platforms_side.driving_side`
    pub platforms_side_driving_side: DrivingSide,
}

/// The side of the road vehicles drive on
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DrivingSide {
    Right,
    Left,
}

/// Options of the converter
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConvertOptions {
    pub workarounds: Workarounds,
}

/// What the converter may do to get a linestring out of a route that is not one
#[derive(Clone, Debug, PartialEq)]
pub struct Workarounds {
    /// reorder the ways
    pub sort: bool,
    /// join the ways over gaps
    pub join_gaps: Option<JoinGaps>,
    /// leave out one small way or one small group of ways
    pub remove_ways: Option<RemoveWays>,
    /// keep only the first time each way is listed
    pub remove_duplicates: bool,
    /// splice a loop listed apart from the route into it
    pub splice_loops: bool,
    /// drive a dead end that is listed once out and back
    pub drive_back_spurs: Option<DriveBackSpurs>,
    /// drive a roundabout listed whole from the node the route enters it by to the
    /// node it leaves it by only
    pub cut_roundabouts: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct JoinGaps {
    /// longest gap that is joined, in meters
    pub max_gap_m: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RemoveWays {
    /// share of the total way length that may be left out
    pub max_length_share: f64,
    /// only tried when the ways form at most this many disconnected groups
    pub max_components: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DriveBackSpurs {
    /// share of the route length that may be driven back
    pub max_length_share: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            modes: DEFAULT_MODES.iter().map(|m| m.to_string()).collect(),
            check: Some(CheckOptions::default()),
            convert: Some(ConvertOptions::default()),
            layout: Layout::default(),
            format: Format::default(),
        }
    }
}

impl Default for CheckOptions {
    fn default() -> Self {
        CheckOptions {
            disabled: HashSet::new(),
            strict_2011: false,
            stops_near_route_max_distance_m: 50.0,
            stop_platform_pairs_near_max_distance_m: 50.0,
            ways_end_near_platforms_max_distance_m: 30.0,
            platforms_side_driving_side: DrivingSide::Right,
        }
    }
}

impl Default for Workarounds {
    fn default() -> Self {
        Workarounds {
            sort: true,
            join_gaps: Some(JoinGaps::default()),
            remove_ways: Some(RemoveWays::default()),
            remove_duplicates: true,
            splice_loops: true,
            drive_back_spurs: Some(DriveBackSpurs::default()),
            cut_roundabouts: true,
        }
    }
}

impl Default for JoinGaps {
    fn default() -> Self {
        JoinGaps { max_gap_m: 150.0 }
    }
}

impl Default for RemoveWays {
    fn default() -> Self {
        RemoveWays {
            max_length_share: 0.02,
            max_components: 2,
        }
    }
}

impl Default for DriveBackSpurs {
    fn default() -> Self {
        DriveBackSpurs {
            max_length_share: 0.25,
        }
    }
}

impl Workarounds {
    /// every workaround switched off: the ways are only joined in the listed order
    pub fn none() -> Self {
        Workarounds {
            sort: false,
            join_gaps: None,
            remove_ways: None,
            remove_duplicates: false,
            splice_loops: false,
            drive_back_spurs: None,
            cut_roundabouts: false,
        }
    }

    /// longest gap that is joined, in meters; 0 when gaps are not joined
    pub(crate) fn max_gap_m(&self) -> f64 {
        self.join_gaps.as_ref().map_or(0.0, |j| j.max_gap_m)
    }
}

impl CheckOptions {
    pub fn is_enabled(&self, check: &str) -> bool {
        !self.disabled.contains(check)
    }
}

/// The keys of one JSON object, taken one by one so the ones left over can be
/// reported as unknown. `path` is where the object is, for the error messages.
struct Section {
    path: String,
    keys: Map<String, Value>,
}

impl Section {
    fn key_path(&self, key: &str) -> String {
        if self.path.is_empty() {
            key.to_string()
        } else {
            format!("{}.{}", self.path, key)
        }
    }

    /// the object at `key`: empty when the key is omitted or `true`, `None` when `false`
    fn section(&mut self, key: &str) -> Result<Option<Section>, String> {
        let path = self.key_path(key);
        let keys = match self.keys.remove(key) {
            None | Some(Value::Bool(true)) => Map::new(),
            Some(Value::Bool(false)) => return Ok(None),
            Some(Value::Object(keys)) => keys,
            Some(_) => return Err(format!("\"{path}\" must be true, false or an object")),
        };
        Ok(Some(Section { path, keys }))
    }

    /// whether `key`, which has no options of its own, is on
    fn switch(&mut self, key: &str) -> Result<bool, String> {
        match self.section(key)? {
            Some(section) => section.finish().map(|_| true),
            None => Ok(false),
        }
    }

    /// `key` as a boolean that is off when omitted
    fn flag(&mut self, key: &str) -> Result<bool, String> {
        match self.keys.remove(key) {
            None => Ok(false),
            Some(Value::Bool(on)) => Ok(on),
            Some(_) => Err(format!("{} must be true or false", self.key_path(key))),
        }
    }

    fn number(&mut self, key: &str, default: f64) -> Result<f64, String> {
        match self.keys.remove(key) {
            None => Ok(default),
            Some(value) => value
                .as_f64()
                .filter(|n| *n >= 0.0)
                .ok_or_else(|| format!("\"{}\" must be a number >= 0", self.key_path(key))),
        }
    }

    fn driving_side(&mut self, key: &str) -> Result<DrivingSide, String> {
        match self.keys.remove(key) {
            None => Ok(DrivingSide::Right),
            Some(Value::String(side)) if side == "right" => Ok(DrivingSide::Right),
            Some(Value::String(side)) if side == "left" => Ok(DrivingSide::Left),
            Some(_) => Err(format!(
                "\"{}\" must be \"right\" or \"left\"",
                self.key_path(key)
            )),
        }
    }

    /// the value of the string at `key`, its default when the key is omitted
    fn parsed<T: Default + std::str::FromStr<Err = String>>(
        &mut self,
        key: &str,
    ) -> Result<T, String> {
        match self.keys.remove(key) {
            None => Ok(T::default()),
            Some(Value::String(text)) => text
                .parse()
                .map_err(|e| format!("\"{}\": {e}", self.key_path(key))),
            Some(_) => Err(format!("\"{}\" must be a string", self.key_path(key))),
        }
    }

    fn count(&mut self, key: &str, default: usize) -> Result<usize, String> {
        match self.keys.remove(key) {
            None => Ok(default),
            Some(value) => value
                .as_u64()
                .map(|n| n as usize)
                .ok_or_else(|| format!("\"{}\" must be an integer >= 0", self.key_path(key))),
        }
    }

    fn strings(&mut self, key: &str) -> Result<Option<Vec<String>>, String> {
        let Some(value) = self.keys.remove(key) else {
            return Ok(None);
        };
        let strings = value.as_array().and_then(|items| {
            items
                .iter()
                .map(|item| item.as_str().map(str::to_string))
                .collect::<Option<Vec<String>>>()
        });
        strings
            .map(Some)
            .ok_or_else(|| format!("\"{}\" must be an array of strings", self.key_path(key)))
    }

    /// error if a key was not taken
    fn finish(self) -> Result<(), String> {
        match self.keys.keys().next() {
            Some(key) => Err(format!("unknown key \"{}\"", self.key_path(key))),
            None => Ok(()),
        }
    }
}

impl Options {
    /// Options from the JSON text of a config file
    pub fn from_json(json: &str) -> Result<Options, String> {
        let value: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        Options::from_value(value)
    }

    fn from_value(value: Value) -> Result<Options, String> {
        let Value::Object(keys) = value else {
            return Err("the options must be an object".to_string());
        };
        let mut root = Section {
            path: String::new(),
            keys,
        };
        let options = Options {
            modes: root.strings("modes")?.unwrap_or(Options::default().modes),
            check: root.section("check")?.map(check_options).transpose()?,
            convert: root.section("convert")?.map(convert_options).transpose()?,
            layout: root.parsed("layout")?,
            format: root.parsed("format")?,
        };
        root.finish()?;
        Ok(options)
    }
}

fn check_options(mut check: Section) -> Result<CheckOptions, String> {
    let mut options = CheckOptions {
        strict_2011: check.flag("strict_2011")?,
        ..CheckOptions::default()
    };
    for (id, _, _) in CHECKS {
        let Some(mut section) = check.section(id)? else {
            options.disabled.insert(id.to_string());
            continue;
        };
        match id {
            "stops_near_route" => {
                options.stops_near_route_max_distance_m =
                    section.number("max_distance_m", options.stops_near_route_max_distance_m)?
            }
            "stop_platform_pairs_near" => {
                options.stop_platform_pairs_near_max_distance_m = section.number(
                    "max_distance_m",
                    options.stop_platform_pairs_near_max_distance_m,
                )?
            }
            "ways_end_near_platforms" => {
                options.ways_end_near_platforms_max_distance_m = section.number(
                    "max_distance_m",
                    options.ways_end_near_platforms_max_distance_m,
                )?
            }
            "platforms_side" => {
                options.platforms_side_driving_side = section.driving_side("driving_side")?
            }
            _ => {}
        }
        section.finish()?;
    }
    check.finish()?;
    Ok(options)
}

fn convert_options(mut convert: Section) -> Result<ConvertOptions, String> {
    let workarounds = match convert.section("workarounds")? {
        Some(section) => workarounds(section)?,
        None => Workarounds::none(),
    };
    convert.finish()?;
    Ok(ConvertOptions { workarounds })
}

fn workarounds(mut section: Section) -> Result<Workarounds, String> {
    let defaults = Workarounds::default();
    let sort = section.switch("sort")?;
    let join_gaps = match section.section("join_gaps")? {
        Some(mut join) => {
            let max_gap_m = join.number("max_gap_m", defaults.max_gap_m())?;
            join.finish()?;
            Some(JoinGaps { max_gap_m })
        }
        None => None,
    };
    let remove_ways = match section.section("remove_ways")? {
        Some(mut remove) => {
            let default = RemoveWays::default();
            let remove_ways = RemoveWays {
                max_length_share: remove.number("max_length_share", default.max_length_share)?,
                max_components: remove.count("max_components", default.max_components)?,
            };
            remove.finish()?;
            Some(remove_ways)
        }
        None => None,
    };
    let remove_duplicates = section.switch("remove_duplicates")?;
    let splice_loops = section.switch("splice_loops")?;
    let drive_back_spurs = match section.section("drive_back_spurs")? {
        Some(mut spurs) => {
            let default = DriveBackSpurs::default().max_length_share;
            let max_length_share = spurs.number("max_length_share", default)?;
            spurs.finish()?;
            Some(DriveBackSpurs { max_length_share })
        }
        None => None,
    };
    let cut_roundabouts = section.switch("cut_roundabouts")?;
    section.finish()?;
    Ok(Workarounds {
        sort,
        join_gaps,
        remove_ways,
        remove_duplicates,
        splice_loops,
        drive_back_spurs,
        cut_roundabouts,
    })
}

impl<'de> serde::Deserialize<'de> for Options {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Options::from_value(value).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_object_is_the_defaults() {
        assert_eq!(Options::from_json("{}").unwrap(), Options::default());
    }

    #[test]
    fn the_documented_defaults_are_the_defaults() {
        let json = r#"{
            "modes": ["bus", "tram", "train", "subway", "light_rail", "monorail", "trolleybus"],
            "check": {
                "stops_near_route": { "max_distance_m": 50 },
                "stop_platform_pairs_near": { "max_distance_m": 50 },
                "ways_end_near_platforms": { "max_distance_m": 30 },
                "platforms_side": { "driving_side": "right" }
            },
            "convert": {
                "workarounds": {
                    "sort": true,
                    "join_gaps": { "max_gap_m": 150 },
                    "remove_ways": { "max_length_share": 0.02, "max_components": 2 },
                    "remove_duplicates": true,
                    "splice_loops": true,
                    "drive_back_spurs": { "max_length_share": 0.25 },
                    "cut_roundabouts": true
                }
            },
            "layout": "grouped",
            "format": "json"
        }"#;
        assert_eq!(Options::from_json(json).unwrap(), Options::default());
    }

    #[test]
    fn layout_and_format() {
        let options = Options::from_json(r#"{"layout": "flat", "format": "msgpack"}"#).unwrap();
        assert_eq!(options.layout, Layout::Flat);
        assert_eq!(options.format, Format::MessagePack);
        assert_eq!(
            Options::from_json(r#"{"layout": "nested"}"#).unwrap_err(),
            "\"layout\": unknown layout \"nested\": it is grouped or flat"
        );
        assert_eq!(
            Options::from_json(r#"{"format": 1}"#).unwrap_err(),
            "\"format\" must be a string"
        );
    }

    #[test]
    fn true_is_the_defaults_at_every_level() {
        let json = r#"{
            "check": true,
            "convert": { "workarounds": { "join_gaps": true, "remove_ways": true } }
        }"#;
        assert_eq!(Options::from_json(json).unwrap(), Options::default());
        let json = r#"{ "check": { "stops_near_route": true }, "convert": true }"#;
        assert_eq!(Options::from_json(json).unwrap(), Options::default());
    }

    #[test]
    fn false_switches_off_at_every_level() {
        let options = Options::from_json(r#"{ "check": false }"#).unwrap();
        assert_eq!(options.check, None);
        assert_eq!(options.convert, Some(ConvertOptions::default()));

        let options = Options::from_json(r#"{ "convert": false }"#).unwrap();
        assert_eq!(options.check, Some(CheckOptions::default()));
        assert_eq!(options.convert, None);

        let options = Options::from_json(r#"{ "check": { "version_tag": false } }"#).unwrap();
        let check = options.check.unwrap();
        assert!(!check.is_enabled("version_tag"));
        assert!(check.is_enabled("stops_order"));

        let options = Options::from_json(r#"{ "convert": { "workarounds": false } }"#).unwrap();
        assert_eq!(options.convert.unwrap().workarounds, Workarounds::none());

        let json = r#"{ "convert": { "workarounds": {
            "sort": false, "join_gaps": false, "remove_ways": false,
            "remove_duplicates": false, "splice_loops": false, "drive_back_spurs": false,
            "cut_roundabouts": false
        } } }"#;
        let options = Options::from_json(json).unwrap();
        assert_eq!(options.convert.unwrap().workarounds, Workarounds::none());
    }

    #[test]
    fn an_object_overrides_only_the_given_keys() {
        let json = r#"{
            "modes": ["bus", "ferry"],
            "check": { "stops_near_route": { "max_distance_m": 20 } },
            "convert": { "workarounds": {
                "join_gaps": { "max_gap_m": 500 },
                "remove_ways": { "max_components": 1 },
                "drive_back_spurs": { "max_length_share": 0.1 }
            } }
        }"#;
        let options = Options::from_json(json).unwrap();
        assert_eq!(options.modes, vec!["bus", "ferry"]);
        let check = options.check.unwrap();
        assert_eq!(check.stops_near_route_max_distance_m, 20.0);
        assert_eq!(check.stop_platform_pairs_near_max_distance_m, 50.0);
        let workarounds = options.convert.unwrap().workarounds;
        assert_eq!(workarounds.join_gaps, Some(JoinGaps { max_gap_m: 500.0 }));
        assert_eq!(
            workarounds.remove_ways,
            Some(RemoveWays {
                max_length_share: 0.02,
                max_components: 1
            })
        );
        assert_eq!(
            workarounds.drive_back_spurs,
            Some(DriveBackSpurs {
                max_length_share: 0.1
            })
        );
        assert!(workarounds.sort);
    }

    #[test]
    fn unknown_keys_are_rejected_at_every_level() {
        for (json, key) in [
            (r#"{ "mode": [] }"#, "mode"),
            (
                r#"{ "check": { "no_such_check": false } }"#,
                "check.no_such_check",
            ),
            (
                r#"{ "check": { "version_tag": { "value": 2 } } }"#,
                "check.version_tag.value",
            ),
            (
                r#"{ "check": { "stops_near_route": { "max_distance": 5 } } }"#,
                "check.stops_near_route.max_distance",
            ),
            (r#"{ "convert": { "gap": 150 } }"#, "convert.gap"),
            (
                r#"{ "convert": { "workarounds": { "sorted": true } } }"#,
                "convert.workarounds.sorted",
            ),
            (
                r#"{ "convert": { "workarounds": { "sort": { "by": "id" } } } }"#,
                "convert.workarounds.sort.by",
            ),
            (
                r#"{ "convert": { "workarounds": { "join_gaps": { "gap": 1 } } } }"#,
                "convert.workarounds.join_gaps.gap",
            ),
        ] {
            assert_eq!(
                Options::from_json(json).unwrap_err(),
                format!("unknown key \"{key}\""),
                "{json}"
            );
        }
    }

    #[test]
    fn wrong_types_are_rejected() {
        for json in [
            "[]",
            r#"{ "modes": "bus" }"#,
            r#"{ "check": 1 }"#,
            r#"{ "convert": { "workarounds": { "join_gaps": { "max_gap_m": "150" } } } }"#,
            r#"{ "convert": { "workarounds": { "remove_ways": { "max_components": 1.5 } } } }"#,
            "{",
        ] {
            assert!(Options::from_json(json).is_err(), "{}", json);
        }
    }

    #[test]
    fn deserializes_with_serde() {
        let options: Options = serde_json::from_str(r#"{ "convert": false }"#).unwrap();
        assert_eq!(options.convert, None);
        assert!(serde_json::from_str::<Options>(r#"{ "nope": 1 }"#).is_err());
    }
}
