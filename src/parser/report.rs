use serde_json::{json, Map, Value};

/// Type of an osm object
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OsmType {
    Node,
    Way,
    Relation,
}

impl OsmType {
    pub fn as_str(&self) -> &'static str {
        match self {
            OsmType::Node => "node",
            OsmType::Way => "way",
            OsmType::Relation => "relation",
        }
    }
}

/// How bad a finding is. The order is from least to most severe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

/// How current mapping practice treats a rule of the 2011 PTv2 proposal (see `ptv2-drift.md`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drift {
    /// practice does not follow the rule: reported as `info`
    Relaxed,
    /// practice is the opposite of the rule: not reported
    Contradicted,
}

impl Drift {
    pub fn as_str(&self) -> &'static str {
        match self {
            Drift::Relaxed => "relaxed",
            Drift::Contradicted => "contradicted",
        }
    }
}

/// Result of one check: the worst severity among its issues, or why it did not run
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    Info,
    Warning,
    Error,
    /// not run: the reason is `disabled` or `<other check> failed`
    Skipped(String),
}

impl Status {
    pub fn as_str(&self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Info => "info",
            Status::Warning => "warning",
            Status::Error => "error",
            Status::Skipped(_) => "skipped",
        }
    }
}

impl From<Severity> for Status {
    fn from(severity: Severity) -> Self {
        match severity {
            Severity::Info => Status::Info,
            Severity::Warning => Status::Warning,
            Severity::Error => Status::Error,
        }
    }
}

/// One entry per check, always all of them, in a fixed order
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    /// stable snake_case id
    pub check: &'static str,
    /// `tags`, `members`, `stops` or `ways` (checker only)
    pub group: Option<&'static str>,
    /// `ptv2` when the rule is in the PTv2 proposal, `custom` when it is not (checker only)
    pub category: Option<&'static str>,
    /// the v4 parse status code this check replaces, where there is one (converter only)
    pub code: Option<u64>,
    /// set when the rule is in the PTv2 proposal but practice drifted from it
    pub drift: Option<Drift>,
    pub status: Status,
}

/// An osm object involved in a finding
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub osm_type: OsmType,
    pub id: u64,
    /// role of the object when it is a member of the relation
    pub role: Option<String>,
}

/// One finding of a check
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub check: &'static str,
    pub group: Option<&'static str>,
    pub category: Option<&'static str>,
    /// set when the rule is in the PTv2 proposal but practice drifted from it
    pub drift: Option<Drift>,
    pub severity: Severity,
    /// English, for humans. Not stable.
    pub message: String,
    /// empty when the finding is about the relation itself
    pub elements: Vec<Element>,
    /// `[minLon, minLat, maxLon, maxLat]` around the elements whose coordinates are loaded
    pub bbox: Option<[f64; 4]>,
    /// machine-readable details
    pub data: Map<String, Value>,
}

/// Checks run on a route and what they found
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Report {
    pub checks: Vec<Check>,
    pub issues: Vec<Issue>,
}

impl Report {
    pub fn check(&self, id: &str) -> Option<&Check> {
        self.checks.iter().find(|c| c.check == id)
    }

    /// the issues of the check `id`
    pub fn issues_of<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Issue> {
        self.issues.iter().filter(move |i| i.check == id)
    }

    /// adds the entry of a check that ran, and its issues
    pub(crate) fn add(&mut self, mut check: Check, issues: Vec<Issue>) {
        check.status = issues
            .iter()
            .map(|i| i.severity)
            .max()
            .map_or(Status::Ok, Status::from);
        self.checks.push(check);
        self.issues.extend(issues);
    }

    /// adds the entry of a check that did not run
    pub(crate) fn skip(&mut self, mut check: Check, reason: &str) {
        check.status = Status::Skipped(reason.to_string());
        self.checks.push(check);
    }

    pub fn to_json(&self) -> Value {
        json!({
            "checks": self.checks.iter().map(Check::to_json).collect::<Vec<_>>(),
            "issues": self.issues.iter().map(Issue::to_json).collect::<Vec<_>>(),
        })
    }
}

impl Check {
    pub(crate) fn new(
        check: &'static str,
        group: Option<&'static str>,
        category: Option<&'static str>,
        code: Option<u64>,
    ) -> Self {
        Check {
            check,
            group,
            category,
            code,
            drift: None,
            status: Status::Ok,
        }
    }

    fn to_json(&self) -> Value {
        let mut json = Map::new();
        json.insert("check".to_string(), json!(self.check));
        if let Some(group) = self.group {
            json.insert("group".to_string(), json!(group));
        }
        if let Some(category) = self.category {
            json.insert("category".to_string(), json!(category));
        }
        if let Some(code) = self.code {
            json.insert("code".to_string(), json!(code));
        }
        if let Some(drift) = self.drift {
            json.insert("drift".to_string(), json!(drift.as_str()));
        }
        json.insert("status".to_string(), json!(self.status.as_str()));
        if let Status::Skipped(reason) = &self.status {
            json.insert("reason".to_string(), json!(reason));
        }
        Value::Object(json)
    }
}

impl Element {
    fn to_json(&self) -> Value {
        let mut json = Map::new();
        json.insert("type".to_string(), json!(self.osm_type.as_str()));
        json.insert("id".to_string(), json!(self.id));
        if let Some(role) = &self.role {
            json.insert("role".to_string(), json!(role));
        }
        Value::Object(json)
    }
}

impl Issue {
    fn to_json(&self) -> Value {
        let mut json = Map::new();
        json.insert("check".to_string(), json!(self.check));
        if let Some(group) = self.group {
            json.insert("group".to_string(), json!(group));
        }
        if let Some(category) = self.category {
            json.insert("category".to_string(), json!(category));
        }
        if let Some(drift) = self.drift {
            json.insert("drift".to_string(), json!(drift.as_str()));
        }
        json.insert("severity".to_string(), json!(self.severity.as_str()));
        json.insert("message".to_string(), json!(self.message));
        let elements: Vec<Value> = self.elements.iter().map(Element::to_json).collect();
        json.insert("elements".to_string(), json!(elements));
        if let Some(bbox) = self.bbox {
            json.insert("bbox".to_string(), json!(bbox));
        }
        json.insert("data".to_string(), Value::Object(self.data.clone()));
        Value::Object(json)
    }
}

/// `[minLon, minLat, maxLon, maxLat]` around `(lon, lat)` points, `None` when there are none
pub(crate) fn bbox(points: impl Iterator<Item = (f64, f64)>) -> Option<[f64; 4]> {
    points.fold(None, |bbox, (lon, lat)| {
        Some(match bbox {
            None => [lon, lat, lon, lat],
            Some([w, s, e, n]) => [w.min(lon), s.min(lat), e.max(lon), n.max(lat)],
        })
    })
}
