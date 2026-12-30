use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::PyType;
use pyo3::BoundObject;
use std::sync::Mutex;

use osmptparser::{Options, OsmType, Parser as LibParser, Report, StationGeometry, Tags};

fn threads(num_threads_option: Option<usize>) -> usize {
    num_threads_option.unwrap_or_else(num_cpus::get)
}

/// osmptparser options from None (defaults), a dict or a JSON string
fn options(py: Python<'_>, options: Option<Bound<'_, PyAny>>) -> PyResult<Options> {
    let json = match options {
        None => return Ok(Options::default()),
        Some(o) => match o.extract::<String>() {
            Ok(text) => text,
            Err(_) => py.import("json")?.call_method1("dumps", (o,))?.extract()?,
        },
    };
    Options::from_json(&json).map_err(PyValueError::new_err)
}

/// a report as the dict of its JSON: {'checks': [...], 'issues': [...]}
fn report<'py>(py: Python<'py>, report: &Option<Report>) -> PyResult<Bound<'py, PyAny>> {
    match report {
        None => Ok(py.None().into_bound(py)),
        Some(r) => py
            .import("json")?
            .call_method1("loads", (r.to_json().to_string(),)),
    }
}

/// A list of objects handed to Python on the first read, and the same list returned on the next
/// ones: the Rust values are moved into it, so they are never held twice.
struct Handed<T> {
    items: Mutex<Vec<T>>,
    list: PyOnceLock<Py<PyAny>>,
}

impl<T> From<Vec<T>> for Handed<T> {
    fn from(items: Vec<T>) -> Self {
        Handed {
            items: Mutex::new(items),
            list: PyOnceLock::new(),
        }
    }
}

impl<T> Handed<T> {
    fn get<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>>
    where
        Vec<T>: IntoPyObject<'py>,
    {
        self.list
            .get_or_try_init(py, || {
                let items = std::mem::take(&mut *self.items.lock().unwrap());
                Ok(items
                    .into_pyobject(py)
                    .map_err(Into::into)?
                    .into_any()
                    .unbind())
            })
            .map(|list| list.bind(py).clone())
    }
}

fn osm_type_name(t: OsmType) -> &'static str {
    match t {
        OsmType::Node => "node",
        OsmType::Way => "way",
        OsmType::Relation => "relation",
    }
}

fn osm_type_char(t: OsmType) -> &'static str {
    match t {
        OsmType::Node => "n",
        OsmType::Way => "w",
        OsmType::Relation => "r",
    }
}

#[pyclass(dict)]
#[derive(Clone)]
struct Node {
    #[pyo3(get, set)]
    pub id: u64,
    pub tags: Tags,
    #[pyo3(get, set)]
    pub lon: f64,
    #[pyo3(get, set)]
    pub lat: f64,
    #[pyo3(get, set)]
    pub role: String,
}

impl From<osmptparser::Node> for Node {
    fn from(n: osmptparser::Node) -> Self {
        Node {
            id: n.id,
            tags: n.tags,
            lon: n.lon,
            lat: n.lat,
            role: n.role,
        }
    }
}

#[pymethods]
impl Node {
    #[getter(tags)]
    fn get_tags<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.tags.as_ref().into_pyobject(py)?.into_any())
    }

    fn __repr__(&self) -> String {
        format!(
            "Node(id={}, lon={}, lat={}, role={:?})",
            self.id, self.lon, self.lat, self.role
        )
    }
}

#[pyclass]
#[derive(Clone)]
struct Member {
    #[pyo3(get, set)]
    pub osm_type: String,
    #[pyo3(get, set)]
    pub id: u64,
    #[pyo3(get, set)]
    pub role: String,
}

impl From<osmptparser::Member> for Member {
    fn from(m: osmptparser::Member) -> Self {
        Member {
            osm_type: osm_type_name(m.osm_type).to_string(),
            id: m.id,
            role: m.role,
        }
    }
}

#[pymethods]
impl Member {
    fn __repr__(&self) -> String {
        format!(
            "Member(osm_type={:?}, id={}, role={:?})",
            self.osm_type, self.id, self.role
        )
    }
}

#[pyclass]
#[derive(Clone)]
struct ParseStatus {
    #[pyo3(get, set)]
    code: u64,
    #[pyo3(get, set)]
    detail: String,
}

#[pymethods]
impl ParseStatus {
    fn __repr__(&self) -> String {
        format!("ParseStatus(code={}, detail={:?})", self.code, self.detail)
    }
}

impl From<osmptparser::ParseStatus> for ParseStatus {
    fn from(status: osmptparser::ParseStatus) -> Self {
        ParseStatus {
            code: status.code(),
            detail: status.detail().to_string(),
        }
    }
}

#[pyclass(dict)]
struct PublicTransport {
    #[pyo3(get, set)]
    pub id: u64,
    pub tags: Tags,
    pub info: Tags,
    pub stops: Handed<Node>,
    pub geometry: Vec<Vec<(f64, f64)>>, // lon, lat
    pub checker: Option<Report>,
    pub converter: Option<Report>,
    pub way_order: Vec<u64>,
    pub route_master_ids: Vec<u64>,
    pub stop_area_ids: Vec<u64>,
}

impl From<osmptparser::PublicTransport> for PublicTransport {
    fn from(pt: osmptparser::PublicTransport) -> Self {
        PublicTransport {
            id: pt.id,
            tags: pt.tags,
            info: pt.info,
            stops: Handed::from(pt.stops.into_iter().map(Node::from).collect::<Vec<_>>()),
            geometry: pt.geometry,
            checker: pt.checker,
            converter: pt.converter,
            way_order: pt.way_order,
            route_master_ids: pt.route_master_ids,
            stop_area_ids: pt.stop_area_ids,
        }
    }
}

#[pymethods]
impl PublicTransport {
    #[getter(tags)]
    fn get_tags<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.tags.as_ref().into_pyobject(py)?.into_any())
    }

    #[getter(info)]
    fn get_info<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.info.as_ref().into_pyobject(py)?.into_any())
    }

    #[getter(stops)]
    fn get_stops<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.stops.get(py)
    }

    #[getter(geometry)]
    fn get_geometry<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.geometry.clone().into_pyobject(py)?.into_any())
    }

    /// PTv2 checks of the relation, None when the checker is off
    #[getter(checker)]
    fn get_checker<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        report(py, &self.checker)
    }

    /// workarounds applied to build the geometry, None when the converter is off
    #[getter(converter)]
    fn get_converter<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        report(py, &self.converter)
    }

    /// itinerary way ids in the order the converter walked them to build geometry
    #[getter(way_order)]
    fn get_way_order(&self) -> Vec<u64> {
        self.way_order.clone()
    }

    #[getter(route_master_ids)]
    fn get_route_master_ids(&self) -> Vec<u64> {
        self.route_master_ids.clone()
    }

    #[getter(stop_area_ids)]
    fn get_stop_area_ids(&self) -> Vec<u64> {
        self.stop_area_ids.clone()
    }

    fn __repr__(&self) -> String {
        format!(
            "PublicTransport(id={}, name={:?})",
            self.id,
            self.tags.get("name").map(String::as_str).unwrap_or("")
        )
    }
}

#[pyclass(dict)]
struct RouteMaster {
    #[pyo3(get, set)]
    pub id: u64,
    pub tags: Tags,
    pub info: Tags,
    pub members: Handed<Member>,
    pub checker: Option<Report>,
}

impl From<osmptparser::RouteMaster> for RouteMaster {
    fn from(rm: osmptparser::RouteMaster) -> Self {
        RouteMaster {
            id: rm.id,
            tags: rm.tags,
            info: rm.info,
            members: Handed::from(rm.members.into_iter().map(Member::from).collect::<Vec<_>>()),
            checker: rm.checker,
        }
    }
}

#[pymethods]
impl RouteMaster {
    #[getter(tags)]
    fn get_tags<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.tags.as_ref().into_pyobject(py)?.into_any())
    }

    #[getter(info)]
    fn get_info<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.info.as_ref().into_pyobject(py)?.into_any())
    }

    #[getter(members)]
    fn get_members<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.members.get(py)
    }

    #[getter(checker)]
    fn get_checker<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        report(py, &self.checker)
    }

    fn __repr__(&self) -> String {
        format!(
            "RouteMaster(id={}, name={:?})",
            self.id,
            self.tags.get("name").map(String::as_str).unwrap_or("")
        )
    }
}

#[pyclass(dict)]
struct StopArea {
    #[pyo3(get, set)]
    pub id: u64,
    pub tags: Tags,
    pub info: Tags,
    pub members: Handed<Member>,
    pub station_ids: Vec<(String, u64)>,
    pub stop_area_group_ids: Vec<u64>,
    pub checker: Option<Report>,
}

impl From<osmptparser::StopArea> for StopArea {
    fn from(sa: osmptparser::StopArea) -> Self {
        StopArea {
            id: sa.id,
            tags: sa.tags,
            info: sa.info,
            members: Handed::from(sa.members.into_iter().map(Member::from).collect::<Vec<_>>()),
            station_ids: sa
                .station_ids
                .into_iter()
                .map(|(t, id)| (osm_type_char(t).to_string(), id))
                .collect(),
            stop_area_group_ids: sa.stop_area_group_ids,
            checker: sa.checker,
        }
    }
}

#[pymethods]
impl StopArea {
    #[getter(tags)]
    fn get_tags<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.tags.as_ref().into_pyobject(py)?.into_any())
    }

    #[getter(info)]
    fn get_info<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.info.as_ref().into_pyobject(py)?.into_any())
    }

    #[getter(members)]
    fn get_members<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.members.get(py)
    }

    #[getter(station_ids)]
    fn get_station_ids(&self) -> Vec<(String, u64)> {
        self.station_ids.clone()
    }

    #[getter(stop_area_group_ids)]
    fn get_stop_area_group_ids(&self) -> Vec<u64> {
        self.stop_area_group_ids.clone()
    }

    #[getter(checker)]
    fn get_checker<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        report(py, &self.checker)
    }

    fn __repr__(&self) -> String {
        format!(
            "StopArea(id={}, name={:?})",
            self.id,
            self.tags.get("name").map(String::as_str).unwrap_or("")
        )
    }
}

#[pyclass(dict)]
#[derive(Clone)]
struct Station {
    #[pyo3(get, set)]
    pub id: u64,
    #[pyo3(get, set)]
    pub id_type: String,
    pub tags: Tags,
    pub info: Tags,
    pub geometry: StationGeometry,
    pub checker: Option<Report>,
}

impl From<osmptparser::Station> for Station {
    fn from(s: osmptparser::Station) -> Self {
        Station {
            id: s.id,
            id_type: osm_type_char(s.osm_type).to_string(),
            tags: s.tags,
            info: s.info,
            geometry: s.geometry,
            checker: s.checker,
        }
    }
}

#[pymethods]
impl Station {
    #[getter(tags)]
    fn get_tags<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.tags.as_ref().into_pyobject(py)?.into_any())
    }

    #[getter(info)]
    fn get_info<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.info.as_ref().into_pyobject(py)?.into_any())
    }

    #[getter(geometry_type)]
    fn get_geometry_type(&self) -> Option<&'static str> {
        match self.geometry {
            StationGeometry::Point(_) => Some("Point"),
            StationGeometry::Polygon(_) => Some("Polygon"),
            StationGeometry::MultiPolygon(_) => Some("MultiPolygon"),
            StationGeometry::None => None,
        }
    }

    #[getter(geometry)]
    fn get_geometry<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        match &self.geometry {
            StationGeometry::Point(p) => Ok((*p).into_pyobject(py)?.into_any()),
            StationGeometry::Polygon(poly) => Ok(poly.clone().into_pyobject(py)?.into_any()),
            StationGeometry::MultiPolygon(mp) => Ok(mp.clone().into_pyobject(py)?.into_any()),
            StationGeometry::None => Ok(py.None().into_bound(py)),
        }
    }

    #[getter(checker)]
    fn get_checker<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        report(py, &self.checker)
    }

    fn __repr__(&self) -> String {
        format!(
            "Station(id={}{}, name={:?})",
            self.id_type,
            self.id,
            self.tags.get("name").map(String::as_str).unwrap_or("")
        )
    }
}

#[pyclass(dict)]
struct StopAreaGroup {
    #[pyo3(get, set)]
    pub id: u64,
    pub tags: Tags,
    pub info: Tags,
    pub members: Handed<Member>,
    pub checker: Option<Report>,
}

impl From<osmptparser::StopAreaGroup> for StopAreaGroup {
    fn from(g: osmptparser::StopAreaGroup) -> Self {
        StopAreaGroup {
            id: g.id,
            tags: g.tags,
            info: g.info,
            members: Handed::from(g.members.into_iter().map(Member::from).collect::<Vec<_>>()),
            checker: g.checker,
        }
    }
}

#[pymethods]
impl StopAreaGroup {
    #[getter(tags)]
    fn get_tags<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.tags.as_ref().into_pyobject(py)?.into_any())
    }

    #[getter(info)]
    fn get_info<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.info.as_ref().into_pyobject(py)?.into_any())
    }

    #[getter(members)]
    fn get_members<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.members.get(py)
    }

    #[getter(checker)]
    fn get_checker<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        report(py, &self.checker)
    }

    fn __repr__(&self) -> String {
        format!(
            "StopAreaGroup(id={}, name={:?})",
            self.id,
            self.tags.get("name").map(String::as_str).unwrap_or("")
        )
    }
}

#[pyclass]
struct PublicTransportSet {
    routes: Handed<PublicTransport>,
    route_masters: Handed<RouteMaster>,
    stop_areas: Handed<StopArea>,
    stations: Handed<Station>,
    stop_area_groups: Handed<StopAreaGroup>,
    repr: String,
}

impl From<osmptparser::PublicTransportSet> for PublicTransportSet {
    fn from(set: osmptparser::PublicTransportSet) -> Self {
        fn handed<S, T: From<S>>(items: Vec<S>) -> Handed<T> {
            Handed::from(items.into_iter().map(T::from).collect::<Vec<_>>())
        }
        PublicTransportSet {
            repr: format!(
                "PublicTransportSet(routes={}, route_masters={}, stop_areas={}, stations={}, stop_area_groups={})",
                set.routes.len(),
                set.route_masters.len(),
                set.stop_areas.len(),
                set.stations.len(),
                set.stop_area_groups.len()
            ),
            routes: handed(set.routes),
            route_masters: handed(set.route_masters),
            stop_areas: handed(set.stop_areas),
            stations: handed(set.stations),
            stop_area_groups: handed(set.stop_area_groups),
        }
    }
}

#[pymethods]
impl PublicTransportSet {
    #[getter(routes)]
    fn get_routes<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.routes.get(py)
    }

    #[getter(route_masters)]
    fn get_route_masters<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.route_masters.get(py)
    }

    #[getter(stop_areas)]
    fn get_stop_areas<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.stop_areas.get(py)
    }

    #[getter(stations)]
    fn get_stations<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.stations.get(py)
    }

    #[getter(stop_area_groups)]
    fn get_stop_area_groups<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.stop_area_groups.get(py)
    }

    fn __repr__(&self) -> String {
        self.repr.clone()
    }
}

#[pyclass(dict)]
struct Area {
    #[pyo3(get, set)]
    pub id: u64,
    #[pyo3(get, set)]
    pub id_type: String,
    pub tags: Tags,
    pub info: Tags,
    pub geometry: Vec<Vec<Vec<(f64, f64)>>>, // polygons -> rings -> (lon, lat)
    pub status: ParseStatus,
}

impl From<osmptparser::Area> for Area {
    fn from(a: osmptparser::Area) -> Self {
        Area {
            id: a.id,
            id_type: a.id_type.to_string(),
            tags: a.tags,
            info: a.info,
            geometry: a.geometry,
            status: a.parse_status.into(),
        }
    }
}

#[pymethods]
impl Area {
    #[getter(tags)]
    fn get_tags<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.tags.as_ref().into_pyobject(py)?.into_any())
    }

    #[getter(info)]
    fn get_info<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.info.as_ref().into_pyobject(py)?.into_any())
    }

    #[getter(geometry)]
    fn get_geometry<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(self.geometry.clone().into_pyobject(py)?.into_any())
    }

    #[getter(status)]
    fn get_status(&self) -> ParseStatus {
        self.status.clone()
    }

    fn __repr__(&self) -> String {
        format!(
            "Area(id={}{}, name={:?}, status={})",
            self.id_type,
            self.id,
            self.tags.get("name").map(String::as_str).unwrap_or(""),
            self.status.code
        )
    }
}

#[pyclass]
struct Parser {
    p: LibParser,
}

#[pymethods]
impl Parser {
    /// Parse the public transport v2 relations of a .pbf, OSM JSON or OSM XML file.
    /// `options` are the osmptparser options as a dict or a JSON string
    #[classmethod]
    #[pyo3(signature = (path, num_threads=None, options=None))]
    fn new_ptv2(
        _cls: &Bound<'_, PyType>,
        py: Python<'_>,
        path: String,
        num_threads: Option<usize>,
        options: Option<Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let n = threads(num_threads);
        let options = self::options(py, options)?;
        let p = py.detach(move || LibParser::new_ptv2(&path, n, &options))?;
        Ok(Parser { p })
    }

    /// Parse the administrative area relations of a .pbf file
    #[classmethod]
    #[pyo3(signature = (path, num_threads=None))]
    fn new_aa(
        _cls: &Bound<'_, PyType>,
        py: Python<'_>,
        path: String,
        num_threads: Option<usize>,
    ) -> PyResult<Self> {
        let n = threads(num_threads);
        let p = py.detach(move || LibParser::new_aa(&path, n))?;
        Ok(Parser { p })
    }

    /// Parse the relations and ways of a .pbf file matching an osmptparser tag filter
    /// (e.g. "route=bus,trolleybus&type=route")
    #[new]
    #[pyo3(signature = (path, filter, num_threads=None))]
    fn py_new(
        py: Python<'_>,
        path: String,
        filter: String,
        num_threads: Option<usize>,
    ) -> PyResult<Self> {
        let n = threads(num_threads);
        let p = py.detach(move || LibParser::new(&path, n, filter))?;
        Ok(Parser { p })
    }

    /// Build one PublicTransport per parsed relation, checked against PTv2 and converted to
    /// a linestring as the options given to `new_ptv2` say
    fn get_public_transports(&self, py: Python<'_>) -> Vec<PublicTransport> {
        let p = self.p.clone();
        py.detach(move || {
            p.get_public_transports()
                .into_iter()
                .map(PublicTransport::from)
                .collect()
        })
    }

    /// Build the normalized PTv2 set: routes plus their linked route masters, stop areas,
    /// stations and stop area groups, each parsed and checked once
    fn get_public_transport_set(&self, py: Python<'_>) -> PublicTransportSet {
        let p = self.p.clone();
        py.detach(move || PublicTransportSet::from(p.get_public_transport_set()))
    }

    /// Build one Area (multipolygon) per parsed relation plus one per parsed standalone
    /// closed way, bridging gaps up to the given tolerance in meters
    fn get_areas(&self, py: Python<'_>, gap: f64) -> Vec<Area> {
        let p = self.p.clone();
        py.detach(move || p.get_areas(gap).into_iter().map(Area::from).collect())
    }
}

/// Python bindings for osmptparser
#[pymodule]
fn pyosmptparser(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_class::<Node>()?;
    m.add_class::<Member>()?;
    m.add_class::<PublicTransport>()?;
    m.add_class::<RouteMaster>()?;
    m.add_class::<StopArea>()?;
    m.add_class::<Station>()?;
    m.add_class::<StopAreaGroup>()?;
    m.add_class::<PublicTransportSet>()?;
    m.add_class::<Area>()?;
    m.add_class::<Parser>()?;
    m.add_class::<ParseStatus>()?;
    Ok(())
}
