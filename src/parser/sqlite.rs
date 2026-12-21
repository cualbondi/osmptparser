//! A `PublicTransportSet` as a SQLite database: one table for each kind of object and
//! one for each link between them. Tags, members and reports are JSON text, geometries
//! are WKB (little endian, longitude and latitude)
use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OpenFlags};
use serde_json::json;

use super::relation::{Member, PublicTransportSet, StationGeometry};

const SCHEMA: &str = "
CREATE TABLE routes (id INTEGER PRIMARY KEY, tags_json TEXT, info_json TEXT,
    geometry_wkb BLOB, stops_json TEXT, checker_json TEXT, converter_json TEXT);
CREATE TABLE route_masters (id INTEGER PRIMARY KEY, tags_json TEXT, info_json TEXT,
    members_json TEXT, checker_json TEXT);
CREATE TABLE stop_areas (id INTEGER PRIMARY KEY, tags_json TEXT, info_json TEXT,
    members_json TEXT, checker_json TEXT);
CREATE TABLE stations (osm_type TEXT, id INTEGER, tags_json TEXT, info_json TEXT,
    geometry_wkb BLOB, checker_json TEXT, PRIMARY KEY (osm_type, id));
CREATE TABLE stop_area_groups (id INTEGER PRIMARY KEY, tags_json TEXT, info_json TEXT,
    members_json TEXT, checker_json TEXT);
CREATE TABLE route_route_masters (route_id INTEGER, route_master_id INTEGER,
    PRIMARY KEY (route_id, route_master_id));
CREATE TABLE route_stop_areas (route_id INTEGER, stop_area_id INTEGER,
    PRIMARY KEY (route_id, stop_area_id));
CREATE TABLE stop_area_stations (stop_area_id INTEGER, station_osm_type TEXT,
    station_id INTEGER, PRIMARY KEY (stop_area_id, station_osm_type, station_id));
CREATE TABLE stop_area_group_stop_areas (stop_area_group_id INTEGER, stop_area_id INTEGER,
    PRIMARY KEY (stop_area_group_id, stop_area_id));
CREATE INDEX route_route_masters_master ON route_route_masters (route_master_id);
CREATE INDEX route_stop_areas_stop_area ON route_stop_areas (stop_area_id);
CREATE INDEX stop_area_stations_station ON stop_area_stations (station_osm_type, station_id);
CREATE INDEX stop_area_group_stop_areas_stop_area ON stop_area_group_stop_areas (stop_area_id);
";

type LonLat = (f64, f64);

/// the header of a WKB geometry of the type `kind` with `count` parts
fn wkb(kind: u32, count: usize) -> Vec<u8> {
    let mut wkb = vec![1];
    wkb.extend(kind.to_le_bytes());
    wkb.extend((count as u32).to_le_bytes());
    wkb
}

fn wkb_points(wkb: &mut Vec<u8>, points: &[LonLat]) {
    wkb.extend((points.len() as u32).to_le_bytes());
    for (lon, lat) in points {
        wkb.extend(lon.to_le_bytes());
        wkb.extend(lat.to_le_bytes());
    }
}

fn wkb_multilinestring(lines: &[Vec<LonLat>]) -> Vec<u8> {
    let mut multi = wkb(5, lines.len());
    for line in lines {
        multi.extend(wkb(2, line.len()));
        multi.truncate(multi.len() - 4);
        wkb_points(&mut multi, line);
    }
    multi
}

fn wkb_polygon(rings: &[Vec<LonLat>]) -> Vec<u8> {
    let mut polygon = wkb(3, rings.len());
    for ring in rings {
        wkb_points(&mut polygon, ring);
    }
    polygon
}

fn wkb_station(geometry: &StationGeometry) -> Option<Vec<u8>> {
    match geometry {
        StationGeometry::Point((lon, lat)) => {
            let mut point = vec![1];
            point.extend(1u32.to_le_bytes());
            point.extend(lon.to_le_bytes());
            point.extend(lat.to_le_bytes());
            Some(point)
        }
        StationGeometry::Polygon(rings) => Some(wkb_polygon(rings)),
        StationGeometry::MultiPolygon(polygons) => {
            let mut multi = wkb(6, polygons.len());
            for rings in polygons {
                multi.extend(wkb_polygon(rings));
            }
            Some(multi)
        }
        StationGeometry::None => None,
    }
}

fn members_json(members: &[Member]) -> String {
    let members: Vec<_> = members.iter().map(Member::to_json_value).collect();
    json!(members).to_string()
}

fn create_temp_file(path: &Path) -> io::Result<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for _ in 0..64 {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut name = path.as_os_str().to_os_string();
        name.push(format!(".tmp.{pid}.{nanos:x}.{n}"));
        let candidate = PathBuf::from(name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => return Ok(candidate),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not create a unique temporary file",
    ))
}

impl PublicTransportSet {
    /// Writes the set to a new SQLite database in the file `path`, replacing it atomically
    pub fn write_sqlite(&self, path: &Path) -> rusqlite::Result<()> {
        let tmp = create_temp_file(path)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let result = self.write_sqlite_new(&tmp);
        if let Err(err) = result {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }
        if let Err(err) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(rusqlite::Error::ToSqlConversionFailure(Box::new(err)));
        }
        Ok(())
    }

    fn write_sqlite_new(&self, path: &Path) -> rusqlite::Result<()> {
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut connection = Connection::open_with_flags(path, flags)?;
        let transaction = connection.transaction()?;
        transaction.execute_batch(SCHEMA)?;
        let tags = |tags: &super::relation::Tags| json!(tags.as_ref()).to_string();
        let report = |report: &Option<super::report::Report>| {
            report.as_ref().map(|report| report.to_json().to_string())
        };
        {
            let mut route =
                transaction.prepare("INSERT INTO routes VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")?;
            let mut master =
                transaction.prepare("INSERT INTO route_route_masters VALUES (?1, ?2)")?;
            let mut area = transaction.prepare("INSERT INTO route_stop_areas VALUES (?1, ?2)")?;
            for r in &self.routes {
                let geometry = r
                    .converter
                    .as_ref()
                    .map(|_| wkb_multilinestring(&r.geometry));
                let stops = r.to_json_value()["features"][1].to_string();
                route.execute(params![
                    r.id,
                    tags(&r.tags),
                    tags(&r.info),
                    geometry,
                    stops,
                    report(&r.checker),
                    report(&r.converter),
                ])?;
                for id in &r.route_master_ids {
                    master.execute(params![r.id, id])?;
                }
                for id in &r.stop_area_ids {
                    area.execute(params![r.id, id])?;
                }
            }

            let mut master =
                transaction.prepare("INSERT INTO route_masters VALUES (?1, ?2, ?3, ?4, ?5)")?;
            for m in &self.route_masters {
                let members = members_json(&m.members);
                let report = report(&m.checker);
                master.execute(params![m.id, tags(&m.tags), tags(&m.info), members, report])?;
            }

            let mut area =
                transaction.prepare("INSERT INTO stop_areas VALUES (?1, ?2, ?3, ?4, ?5)")?;
            let mut station =
                transaction.prepare("INSERT INTO stop_area_stations VALUES (?1, ?2, ?3)")?;
            let mut group = transaction
                .prepare("INSERT OR IGNORE INTO stop_area_group_stop_areas VALUES (?1, ?2)")?;
            for a in &self.stop_areas {
                let members = members_json(&a.members);
                let report = report(&a.checker);
                area.execute(params![a.id, tags(&a.tags), tags(&a.info), members, report])?;
                for (osm_type, id) in &a.station_ids {
                    station.execute(params![a.id, osm_type.as_str(), id])?;
                }
                for id in &a.stop_area_group_ids {
                    group.execute(params![id, a.id])?;
                }
            }

            let mut station =
                transaction.prepare("INSERT INTO stations VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
            for s in &self.stations {
                station.execute(params![
                    s.osm_type.as_str(),
                    s.id,
                    tags(&s.tags),
                    tags(&s.info),
                    wkb_station(&s.geometry),
                    report(&s.checker),
                ])?;
            }

            let mut group =
                transaction.prepare("INSERT INTO stop_area_groups VALUES (?1, ?2, ?3, ?4, ?5)")?;
            for g in &self.stop_area_groups {
                let members = members_json(&g.members);
                let report = report(&g.checker);
                group.execute(params![g.id, tags(&g.tags), tags(&g.info), members, report])?;
            }
        }
        transaction.commit()
    }
}
