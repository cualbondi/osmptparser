mod parser;
#[cfg(target_arch = "wasm32")]
mod wasm;
pub use parser::checker;
pub use parser::entity_checker;
pub use parser::options::{
    CheckOptions, ConvertOptions, DriveBackSpurs, DrivingSide, JoinGaps, Options, RemoveWays,
    Workarounds,
};
pub use parser::output::{write_areas, Format, Layout};
pub use parser::parse_status::ParseStatus;
pub use parser::relation::is_itinerary_role;
pub use parser::relation::Area;
pub use parser::relation::Member;
pub use parser::relation::Node;
pub use parser::relation::PublicTransport;
pub use parser::relation::PublicTransportSet;
pub use parser::relation::Relation;
pub use parser::relation::RouteMaster;
pub use parser::relation::Tags;
pub use parser::relation::Way;
pub use parser::relation::{Station, StationGeometry, StopArea, StopAreaGroup};
pub use parser::report::{Check, Drift, Element, Issue, OsmType, Report, Severity, Status};
pub use parser::Parser;
pub use parser::ParserRelationIterator;
