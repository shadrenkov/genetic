//! A Gantt chart: spec → geometry at once, without a search. The author sets the scale: its first and last day
//! and its unit. The groups are bands across the chart with their labels in a column on the left, two levels at
//! most. A work is a bar from its first day to the end of its last one, a milestone a diamond on its day; the
//! nodes of a band are packed into rows in the order of their days, each into the topmost row where it fits. A
//! label stands inside its bar on as few lines as fit, else beside it; every bar is as high as the tallest label
//! inside a bar, on as many lines as keep the chart on its page. The dependencies are arrows
//! from the end of one node to the start of the next through the free space between the shapes. The nodes, the
//! arrows and the legend are those of every diagram; what only a Gantt chart has is its own section of the
//! geometry. Every size is a key of the `[gantt]` section of the model.

use crate::files::{
    BandGeometry, EdgeGeometry, GanttGeometry, GanttItem, GanttShape, GeometryFile, LabelPlace, NodeGeometry, PeriodGeometry,
    PictureGeometry, TextBoxGeometry, TodayGeometry,
};
use crate::geometry::{check_types, finish_geometry, round};
use crate::geometry::{Area, area, overlap, union};
use crate::settings::{GanttSettings, Settings};
use crate::spec::{Activations, DiagramSpec, SpecContainer, Switch, Volume};
use crate::text::{self, EdgeLabelShape, TextLine};
use crate::hashing::HashMap;

/// The status of a Gantt node that names none.
pub const DEFAULT_STATUS: &str = "planned";
/// The node types a Gantt node takes: its status.
pub(crate) const STATUSES: [&str; 4] = ["done", "planned", "on-track", "off-track"];

/// A whole, in percent.
const PERCENT: f64 = 100.0;
/// A line of text is this many times its font size high.
const LINE_BOX: f64 = 1.2;
/// A picture inside a bar takes this many lines of it.
const PICTURE_LINES: usize = 2;
/// The point and the notch of a short bar take a third of it at most.
const POINT_SHARE: f64 = 1.0 / 3.0;
/// Two edges closer than this meet: half a pixel.
const TOUCH: f64 = 0.5;
/// Two boxes that share less than this, in pixels or square pixels, do not overlap: edges meeting after rounding.
const SLIVER: f64 = 0.01;
/// The margin of a comparison of computed places.
const EPSILON: f64 = 1e-6;
/// A label stands under its bar to go on a stair of labels when its bar starts no farther than this many gaps of
/// the model after the bar of the last label.
const STAIR_GAPS: f64 = 2.0;

// The calendar: a day is its number from 1970-01-01, after the civil-from-days algorithms of H. Hinnant.

/// The number of a day of the civil calendar.
fn day_number(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146_097 + of_cycle - 719_468
}

/// The year, the month and the day of a day number.
fn civil(number: i64) -> (i64, i64, i64) {
    let shifted = number + 719_468;
    let era = shifted.div_euclid(146_097);
    let of_cycle = shifted - era * 146_097;
    let of_era = (of_cycle - of_cycle / 1460 + of_cycle / 36_524 - of_cycle / 146_096) / 365;
    let of_year = of_cycle - (365 * of_era + of_era / 4 - of_era / 100);
    let month_index = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    (era * 400 + of_era + i64::from(month <= 2), month, day)
}

/// The first day of the month `months` after the month of `year` and `month`.
fn month_start(year: i64, month: i64, months: i64) -> i64 {
    let index = year * 12 + month - 1 + months;
    day_number(index.div_euclid(12), index.rem_euclid(12) + 1, 1)
}

/// A day written `YYYY-MM-DD`, a day that exists; none for anything else.
pub(crate) fn parse_day(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let (year, month, day) = (digits(&text[0..4])?, digits(&text[5..7])?, digits(&text[8..10])?);
    if !(1..=12).contains(&month) || day < 1 || day > month_start(year, month, 1) - month_start(year, month, 0) {
        return None;
    }
    Some(day_number(year, month, day))
}

fn digits(part: &str) -> Option<i64> {
    part.bytes().all(|byte| byte.is_ascii_digit()).then(|| part.parse().ok())?
}

// Time: a moment is its number of minutes from 1970-01-01 00:00, a day `DAY` of them. No time zone: the times of
// a chart are those of its reader's clock.

const HOUR: i64 = 60;
const DAY: i64 = 24 * HOUR;
const WEEK: i64 = 7 * DAY;
/// The length of a year on average, a quarter of a leap day included: enough to choose a unit of a scale.
const YEAR: i64 = DAY * 1461 / 4;

/// A moment written `YYYY-MM-DD` — the midnight it starts with — or `YYYY-MM-DDTHH:MM`, and whether it names a
/// time; none for anything else.
fn parse_moment(text: &str) -> Option<(i64, bool)> {
    let Some((date, time)) = text.split_once('T') else { return parse_day(text).map(|day| (day * DAY, false)) };
    let bytes = time.as_bytes();
    if bytes.len() != 5 || bytes[2] != b':' {
        return None;
    }
    let (hour, minute) = (digits(&time[0..2])?, digits(&time[3..5])?);
    (hour * HOUR < DAY && minute < HOUR).then_some((parse_day(date)? * DAY + hour * HOUR + minute, true))
}

/// Where a work or a segment of the scale starts: a day at its first minute.
fn start_of(text: &str) -> Option<i64> {
    parse_moment(text).map(|(moment, _)| moment)
}

/// Where a work or a segment of the scale ends: a day after its last minute, a time at that time.
fn end_of(text: &str) -> Option<i64> {
    parse_moment(text).map(|(moment, time)| if time { moment } else { moment + DAY })
}

/// Where a milestone or today stands: a day at its noon, a time at that time.
fn point_of(text: &str) -> Option<i64> {
    parse_moment(text).map(|(moment, time)| if time { moment } else { moment + DAY / 2 })
}

/// A moment as it is written: a day, and its time when it is not midnight.
fn moment_text(moment: i64) -> String {
    let (year, month, day) = civil(moment.div_euclid(DAY));
    let minute = moment.rem_euclid(DAY);
    match minute {
        0 => format!("{year:04}-{month:02}-{day:02}"),
        _ => format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}", minute / HOUR, minute % HOUR),
    }
}

/// The noon of today in UTC, as a moment.
pub(crate) fn today_utc() -> i64 {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    (seconds / 86_400) as i64 * DAY + DAY / 2
}

/// The unit of a segment of the scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Years,
    Halves,
    Quarters,
    Months,
    Weeks,
    Days,
    Hours,
}

const UNITS: &str = "years, halves, quarters, months, weeks, days or hours";

impl Unit {
    fn parse(name: &str) -> Option<Unit> {
        match name {
            "years" => Some(Unit::Years),
            "halves" => Some(Unit::Halves),
            "quarters" => Some(Unit::Quarters),
            "months" => Some(Unit::Months),
            "weeks" => Some(Unit::Weeks),
            "days" => Some(Unit::Days),
            "hours" => Some(Unit::Hours),
            _ => None,
        }
    }

    fn one(self) -> &'static str {
        match self {
            Unit::Years => "a year",
            Unit::Halves => "a half-year",
            Unit::Quarters => "a quarter",
            Unit::Months => "a month",
            Unit::Weeks => "a week",
            Unit::Days => "a day",
            Unit::Hours => "an hour",
        }
    }
}

/// A period of the scale: its label, its first moment and its length in minutes; `major` — it starts a period of
/// the next order: a year for weeks, months, quarters and half-years, a week for days, a day for hours.
#[derive(Debug, Clone, PartialEq)]
struct Period {
    label: String,
    first: i64,
    length: i64,
    major: bool,
}

/// The period of a unit that holds a moment. A week starts on Monday and is named by its ISO number.
fn period_at(moment: i64, unit: Unit) -> Period {
    let day = moment.div_euclid(DAY);
    let (year, month, date) = civil(day);
    let short = year.rem_euclid(100);
    let months = |label: String, from: i64, count: i64| {
        let first = month_start(year, from, 0);
        Period { label, first: first * DAY, length: (month_start(year, from, count) - first) * DAY, major: from == 1 }
    };
    match unit {
        Unit::Years => Period { major: false, ..months(format!("{year}"), 1, 12) },
        Unit::Halves => months(format!("H{}.{short:02}", (month - 1) / 6 + 1), (month - 1) / 6 * 6 + 1, 6),
        Unit::Quarters => months(format!("Q{}.{short:02}", (month - 1) / 3 + 1), (month - 1) / 3 * 3 + 1, 3),
        Unit::Months => months(format!("{month:02}.{short:02}"), month, 1),
        Unit::Weeks => {
            // The ISO week and its year are those of its Thursday; 1970-01-01 was a Thursday.
            let monday = day - (day + 3).rem_euclid(7);
            let (week_year, ..) = civil(monday + 3);
            let week = (monday + 3 - day_number(week_year, 1, 1)) / 7 + 1;
            Period { label: format!("W{week:02}.{:02}", week_year.rem_euclid(100)), first: monday * DAY, length: WEEK, major: week == 1 }
        }
        Unit::Days => Period { label: format!("{date:02}.{month:02}"), first: day * DAY, length: DAY, major: (day + 3).rem_euclid(7) == 0 },
        Unit::Hours => {
            let first = moment.div_euclid(HOUR) * HOUR;
            Period { label: format!("{:02}:00", first.rem_euclid(DAY) / HOUR), first, length: HOUR, major: first.rem_euclid(DAY) == 0 }
        }
    }
}

/// The periods of a unit from `start` to `end`, both on the edges of its periods.
fn periods(start: i64, end: i64, unit: Unit) -> Vec<Period> {
    let mut periods = Vec::new();
    let mut moment = start;
    while moment < end {
        let period = period_at(moment, unit);
        moment = period.first + period.length;
        periods.push(period);
    }
    periods
}

// The rules of a Gantt spec.

/// A moment of a field read by `read`: none when the field is absent, an error that names it when it is no moment.
fn moment_of(text: &Option<String>, owner: &str, field: &str, read: fn(&str) -> Option<i64>) -> Result<Option<i64>, String> {
    match text {
        None => Ok(None),
        Some(text) => read(text)
            .map(Some)
            .ok_or_else(|| format!("{owner}: {field} \"{text}\" is not a day YYYY-MM-DD or a time YYYY-MM-DDTHH:MM")),
    }
}

/// The scale of a spec that sets none: from the start of its earliest node to the end of its latest, in the unit
/// that gives about `PERIODS` periods, widened to the edges of the periods.
fn auto_scale(spec: &DiagramSpec) -> (i64, i64, Vec<Period>) {
    let spans: Vec<(i64, i64)> = spec
        .nodes
        .iter()
        .filter_map(|node| match node.end.as_deref() {
            Some(end) => Some((node.start.as_deref().and_then(start_of)?, end_of(end)?)),
            None => node.start.as_deref().and_then(point_of).map(|at| (at, at + 1)),
        })
        .collect();
    let first = spans.iter().map(|span| span.0).min().unwrap_or(0);
    let last = spans.iter().map(|span| span.1).max().unwrap_or(first + DAY).max(first + 1);
    // The nominal length of a period of each unit, in minutes: enough to choose one.
    let nominal = [(Unit::Years, YEAR), (Unit::Halves, YEAR / 2), (Unit::Quarters, YEAR / 4), (Unit::Months, YEAR / 12), (Unit::Weeks, WEEK), (Unit::Days, DAY), (Unit::Hours, HOUR)];
    let distance = |length: i64| ((last - first) as f64 / length as f64 / PERIODS).ln().abs();
    let (unit, _) = nominal.iter().copied().min_by(|a, b| distance(a.1).total_cmp(&distance(b.1))).expect("there are units");
    let start = period_at(first, unit).first;
    let end = period_at(last - 1, unit);
    let end = end.first + end.length;
    (start, end, periods(start, end, unit))
}

/// About so many periods on a scale the engine chooses.
const PERIODS: f64 = 10.0;

/// The scale of a valid Gantt spec: its first moment, the moment it ends and its periods. Every segment starts and
/// ends on the edges of the periods of its unit, and starts where the segment before it ends. A spec without a
/// scale gets one from the days of its nodes.
fn scale_of(spec: &DiagramSpec) -> Result<(i64, i64, Vec<Period>), String> {
    let Some(segments) = spec.scale.as_ref() else { return Ok(auto_scale(spec)) };
    if segments.is_empty() {
        return Err("scale: the list of segments is empty".into());
    }
    let mut spans = Vec::new();
    let mut ends: Vec<i64> = Vec::new();
    for (index, segment) in segments.iter().enumerate() {
        let owner = format!("scale[{index}]");
        let start = moment_of(&segment.start, &owner, "start", start_of)?.ok_or_else(|| format!("{owner}: start is missing"))?;
        let end = moment_of(&segment.end, &owner, "end", end_of)?.ok_or_else(|| format!("{owner}: end is missing"))?;
        let name = segment.unit.as_deref().ok_or_else(|| format!("{owner}: unit is missing — {UNITS}"))?;
        let unit = Unit::parse(name).ok_or_else(|| format!("{owner}: unit \"{name}\": it is {UNITS}"))?;
        if end <= start {
            return Err(format!("{owner}: end is before start"));
        }
        if period_at(start, unit).first != start {
            return Err(format!("{owner}: start {} is not the start of {}", moment_text(start), unit.one()));
        }
        if period_at(end, unit).first != end {
            return Err(format!("{owner}: end {} is not the end of {}", segment.end.as_deref().unwrap_or_default(), unit.one()));
        }
        if let Some(&previous) = ends.last()
            && previous != start
        {
            return Err(format!("{owner}: it starts at {}, not right after scale[{}] ends — at {}", moment_text(start), index - 1, moment_text(previous)));
        }
        spans.extend(periods(start, end, unit));
        ends.push(end);
    }
    Ok((spans[0].first, ends[ends.len() - 1], spans))
}

/// The rules of a Gantt spec beyond those of every spec: the scale, the days of the nodes and their statuses, two
/// levels of groups, dependencies between two nodes, flows of works of the kind auto; no fans and no grid; of the
/// style, the face and the shadow alone.
pub(crate) fn validate(spec: &DiagramSpec) -> Result<(), String> {
    if !spec.fans.is_empty() {
        return Err("fans: a Gantt chart has no fans".into());
    }
    crate::grid::refuse(spec, "a Gantt chart has no grid")?;
    for flow in &spec.flows {
        if flow.kind != "auto" {
            return Err(format!("flow {}: kind {}: a Gantt chart takes flows of the kind auto alone", flow.id, flow.kind));
        }
        if let Some(item) = flow.items.iter().find(|item| spec.containers.iter().any(|container| &container.id == *item)) {
            return Err(format!("flow {}: {item} is a group; a flow of a Gantt chart joins works and milestones", flow.id));
        }
    }
    if spec.style.animation != Switch::Off || spec.style.activations != Activations::Auto {
        return Err("style: a Gantt chart takes face and shadow alone".into());
    }
    moment_of(&spec.today, "today", "the day", point_of)?;
    for node in &spec.nodes {
        let owner = format!("node {}", node.id);
        let start = moment_of(&node.start, &owner, "start", start_of)?.ok_or_else(|| format!("{owner}: start is missing — a Gantt node has a first day"))?;
        if moment_of(&node.end, &owner, "end", end_of)?.is_some_and(|end| end < start) {
            return Err(format!("{owner}: end is before start"));
        }
        if let Some(progress) = node.progress.filter(|progress| !(0.0..=PERCENT).contains(progress)) {
            return Err(format!("{owner}: progress {progress} is not a percent from 0 to 100"));
        }
        if !STATUSES.contains(&node.status()) {
            return Err(format!(
                "{owner}: type \"{}\": a Gantt node is done, planned, on-track or off-track",
                node.node_type
            ));
        }
    }
    scale_of(spec)?;
    let parent_of = spec.parent_container_of();
    for container in &spec.containers {
        if container.contains.is_empty() {
            return Err(format!("container {} is empty", container.id));
        }
        let above = std::iter::successors(parent_of.get(&container.id), |parent| parent_of.get(*parent))
            .take(spec.containers.len() + 1)
            .count();
        if above > spec.containers.len() {
            return Err("containers are nested in a cycle".into());
        }
        if above > 1 {
            return Err(format!("container {}: a Gantt chart nests groups two levels deep at most", container.id));
        }
    }
    for (index, relation) in spec.relations.iter().enumerate() {
        let id = spec.relation_id(index);
        for end in [&relation.from, &relation.to] {
            if spec.containers.iter().any(|container| &container.id == end) {
                return Err(format!("relation {id}: {end} is a group; a dependency joins two works or milestones"));
            }
        }
        if relation.from == relation.to {
            return Err(format!("relation {id}: a node depends on itself"));
        }
    }
    Ok(())
}

/// The fields of the elements of a Gantt spec that its picture does not draw: one warning per element.
pub(crate) fn field_warnings(spec: &DiagramSpec) -> Vec<String> {
    let named = |owner: String, fields: Vec<&str>| (!fields.is_empty()).then(|| format!("{owner}: a Gantt chart does not draw {}", fields.join(", ")));
    let mut warnings = Vec::new();
    for node in &spec.nodes {
        let fields = [
            ("technology", node.technology.is_some()),
            ("icon", node.logo.is_some()),
            ("brand", node.brand.is_some()),
            ("corner", node.corner.is_some()),
            ("table", !node.table.is_empty()),
            ("children", !node.children.is_empty()),
            ("tags", !node.tags.is_empty()),
            ("style", node.style.volume != Volume::Flat),
            ("the progress of a milestone", node.end.is_none() && node.progress.is_some()),
        ];
        warnings.extend(named(format!("node {}", node.id), fields.iter().filter(|(_, set)| *set).map(|(field, _)| *field).collect()));
    }
    for container in &spec.containers {
        // The description of an outer group: its label is turned, with no room for a paragraph.
        let outer = container.contains.iter().any(|member| spec.containers.iter().any(|inner| &inner.id == member));
        let fields = [
            ("type", container.container_type.is_some()),
            ("line", container.line.is_some()),
            ("tags", container.tags.is_some()),
            ("description of an outer group", outer && container.description.is_some()),
            ("picture of an outer group", outer && container.picture.is_some()),
        ];
        warnings.extend(named(format!("container {}", container.id), fields.iter().filter(|(_, set)| *set).map(|(field, _)| *field).collect()));
    }
    for (index, relation) in spec.relations.iter().enumerate() {
        let fields = [
            ("label", relation.label.is_some()),
            ("technology", relation.technology.is_some()),
            ("role", relation.role.is_some()),
            ("href", relation.href.is_some()),
            ("signal", relation.signal.is_some()),
            ("reply", relation.reply.is_some()),
        ];
        warnings.extend(named(format!("relation {}", spec.relation_id(index)), fields.iter().filter(|(_, set)| *set).map(|(field, _)| *field).collect()));
    }
    if !spec.tags.is_empty() {
        warnings.push("a Gantt chart does not draw tags".to_string());
    }
    warnings
}

// The chart.

/// The scale across the chart: its periods side by side, of one width.
struct Scale {
    periods: Vec<Period>,
    left: f64,
    width: f64,
}

impl Scale {
    /// The x of a moment; a moment before the scale stands at its left edge, after it at its right edge.
    fn x(&self, moment: i64) -> f64 {
        let first = &self.periods[0];
        let last = &self.periods[self.periods.len() - 1];
        if moment <= first.first {
            return self.left;
        }
        if moment >= last.first + last.length {
            return self.left + self.width * self.periods.len() as f64;
        }
        let index = self.periods.iter().rposition(|period| period.first <= moment).unwrap_or(0);
        let period = &self.periods[index];
        self.left + self.width * (index as f64 + (moment - period.first) as f64 / period.length as f64)
    }

    fn right(&self) -> f64 {
        self.left + self.width * self.periods.len() as f64
    }
}

/// A label: its lines and the width of the widest.
#[derive(Debug, Clone)]
struct Label {
    lines: Vec<String>,
    width: f64,
}

/// The variants of a label from one line to `lines`, wrapped by words, each with the width of its widest line.
fn label_variants(text: &str, font: f64, lines: usize) -> Vec<EdgeLabelShape> {
    text::edge_label_shapes(Some(text), None, false, font, lines)
        .into_iter()
        .map(|shape| EdgeLabelShape { width: widest(&shape.lines, font), ..shape })
        .collect()
}

fn widest(lines: &[String], font: f64) -> f64 {
    lines.iter().map(|line| text::text_width(line, font)).fold(0.0, f64::max)
}

/// The variant of fewest lines that fits the room; none when none does.
fn fitting(variants: &[EdgeLabelShape], room: f64) -> Option<Label> {
    text::label_for(variants, room)
        .filter(|shape| shape.width <= room)
        .map(|shape| Label { lines: shape.lines.clone(), width: shape.width })
}

/// The lines of a label fit inside a bar `width` wide. They start after the start of the bar — a notch of
/// `start[0]` or a straight cut `start[1]` from its left edge —, an inset and `lead`; each ends an inset before the
/// end of the bar at its height — a point of `end[0]` that is deepest at the middle of the bar, or a straight cut
/// `end[1]` —, so a line in the middle has more room than one above or under it. The bar is taken as high as the
/// lines, or two lines with a picture.
fn fits_inside(lines: &[String], width: f64, start: [f64; 2], end: [f64; 2], lead: f64, model: &GanttSettings) -> bool {
    let count = lines.len();
    let half = line_height(if lead > 0.0 { count.max(PICTURE_LINES) } else { count }, model) / 2.0;
    let (font, step, inset) = (model.label_font_pixels, model.label_line_step_pixels, model.label_inset_pixels);
    let from = start[0] + start[1] + inset + lead;
    lines.iter().enumerate().all(|(index, line)| {
        let reach = ((index as f64 - (count as f64 - 1.0) / 2.0).abs() * step + font * LINE_BOX / 2.0) / half;
        from + text::text_width(line, font) <= width - end[0] * reach.min(1.0) - end[1] - inset
    })
}

/// The narrowest variant with its lines cut with `…` to the room.
fn cut_to(variants: &[EdgeLabelShape], room: f64, font: f64) -> Label {
    let narrowest = variants.last().map(|shape| shape.lines.clone()).unwrap_or_default();
    let lines: Vec<String> = narrowest
        .iter()
        .map(|line| {
            if text::text_width(line, font) <= room {
                return line.clone();
            }
            let mut chars: Vec<char> = line.chars().collect();
            while !chars.is_empty() && text::text_width(&format!("{}…", chars.iter().collect::<String>()), font) > room {
                chars.pop();
            }
            format!("{}…", chars.iter().collect::<String>().trim_end())
        })
        .collect();
    Label { width: widest(&lines, font), lines }
}

/// A node of the chart in its row: its shape, its label and the space it takes.
#[derive(Debug, Clone)]
struct Item {
    node: usize,
    first: i64,
    last: Option<i64>,
    shape: GanttShape,
    /// The shape from left to right, and the right edge of the chart.
    left: f64,
    right: f64,
    edge: f64,
    /// Its picture, and the room of it before the text of its label: the picture and a gap; none without one.
    picture: Option<String>,
    lead: f64,
    label: Label,
    place: LabelPlace,
    cut: bool,
    /// The places its label may take, the first preferred: inside its bar alone; after its shape and under it, as
    /// fit the chart; or the one of more room with the label cut.
    places: Vec<(LabelPlace, Label, bool)>,
    /// The space on the line of the bars of its row, an outside label after it included.
    from: f64,
    to: f64,
    /// A label under the shape or over it: the row it stands in and its left and right edges. It takes its own
    /// place in that row, as a bar does, and leaves the rest of the row free.
    hung: Option<(usize, [f64; 2])>,
    /// A bar whose pointed end, or start, may touch the next bar, or the one before, without a gap.
    open_end: bool,
    open_start: bool,
    band: usize,
    row: usize,
}

impl Item {
    /// The item with its label at one of its places, and the space it takes there.
    fn at(&self, (place, label, cut): &(LabelPlace, Label, bool), model: &GanttSettings) -> Item {
        let (bar, cut_left, cut_right) = match self.shape {
            GanttShape::Bar { cut_left, cut_right, .. } => (true, cut_left, cut_right),
            GanttShape::Diamond => (false, false, false),
        };
        let block = self.lead + label.width;
        let (from, to) = match place {
            LabelPlace::After => (self.left, self.right + model.label_gap_pixels + block),
            LabelPlace::Before => (self.left - model.label_gap_pixels - block, self.right),
            _ => (self.left, self.right),
        };
        let hung = matches!(place, LabelPlace::Below | LabelPlace::Above).then(|| {
            let x = self.below_x(block, model);
            (0, [x, x + block])
        });
        Item {
            label: label.clone(),
            place: *place,
            cut: *cut,
            from,
            to,
            hung,
            open_end: bar && !cut_right && *place != LabelPlace::After,
            open_start: bar && !cut_left && *place != LabelPlace::Before,
            ..self.clone()
        }
    }
}

/// The bands of the groups: the leaves of the tree of groups, top to bottom, with the nodes of each; and the
/// outer groups with the first and the last of their leaves.
struct Bands<'a> {
    leaves: Vec<(Option<&'a SpecContainer>, usize, Vec<usize>, Option<usize>)>,
    outers: Vec<(&'a SpecContainer, usize, usize)>,
}

fn bands_of(spec: &DiagramSpec) -> Bands<'_> {
    let parent_of = spec.parent_container_of();
    let node_at = |id: &str| spec.nodes.iter().position(|node| node.id == id);
    let container = |id: &str| spec.containers.iter().find(|container| container.id == id);
    let mut bands = Bands { leaves: Vec::new(), outers: Vec::new() };
    for top in spec.containers.iter().filter(|container| !parent_of.contains_key(&container.id)) {
        let nodes: Vec<usize> = top.contains.iter().filter_map(|member| node_at(member)).collect();
        let inner: Vec<&SpecContainer> = top.contains.iter().filter_map(|member| container(member)).collect();
        if inner.is_empty() {
            bands.leaves.push((Some(top), 0, nodes, None));
            continue;
        }
        let outer = bands.outers.len();
        let first = bands.leaves.len();
        if !nodes.is_empty() {
            bands.leaves.push((None, 1, nodes, Some(outer)));
        }
        for group in inner {
            let nodes = group.contains.iter().filter_map(|member| node_at(member)).collect();
            bands.leaves.push((Some(group), 1, nodes, Some(outer)));
        }
        bands.outers.push((top, first, bands.leaves.len() - 1));
    }
    let loose: Vec<usize> = (0..spec.nodes.len()).filter(|&index| !parent_of.contains_key(&spec.nodes[index].id)).collect();
    if !loose.is_empty() {
        bands.leaves.push((None, 0, loose, None));
    }
    bands
}

fn group_label(container: &SpecContainer) -> String {
    container.label.clone().unwrap_or_else(|| container.id.clone())
}

/// The room two items of a row keep between them: none between a bar and the bar that follows it back to back; a
/// diamond is drawn over a bar and may cover its free end by `milestone_overlap_pixels`; a pixel between two
/// diamonds that face each other; else the gap of the model.
fn gap_between(before: &Item, after: &Item, model: &GanttSettings) -> f64 {
    let diamond = |item: &Item| item.shape == GanttShape::Diamond;
    let free_end = before.open_end || diamond(before) && before.place != LabelPlace::After;
    let free_start = after.open_start || diamond(after) && after.place != LabelPlace::Before;
    match (free_end && free_start, diamond(before), diamond(after)) {
        (true, false, false) => 0.0,
        (true, true, true) => 1.0,
        (true, ..) => -model.milestone_overlap_pixels,
        _ => model.row_gap_pixels,
    }
}

/// Two spans keep the gap of the model between them.
fn apart(one: [f64; 2], two: [f64; 2], model: &GanttSettings) -> bool {
    one[1] + model.row_gap_pixels <= two[0] + EPSILON || two[1] + model.row_gap_pixels <= one[0] + EPSILON
}

/// Two items of a row clear each other on the line of the bars.
fn clear(other: &Item, item: &Item, model: &GanttSettings) -> bool {
    other.to + gap_between(other, item, model) <= item.from + EPSILON || item.to + gap_between(item, other, model) <= other.from + EPSILON
}

/// The labels that stand in a row, under or over the shapes of other rows: their edges.
fn hung_in<'a>(rows: &'a [Vec<usize>], items: &'a [Item], row: usize, skip: Option<usize>) -> impl Iterator<Item = [f64; 2]> + 'a {
    rows.iter().flatten().filter(move |&&at| Some(at) != skip).filter_map(move |&at| items[at].hung.filter(|(own, _)| *own == row).map(|(_, span)| span))
}

/// An item at one of its places in a row, if it fits there: on the line it keeps clear of the items of the row and
/// of the labels that stand in it; a label under or over its shape stands in the nearest row under or over it where
/// its place is free, with only labels between — the labels of short bars one after another make a stair —, under
/// the last row in a new one. `skip` — an item left out, as if it were not placed.
fn placed_in(rows: &[Vec<usize>], items: &[Item], row: usize, trial: &Item, skip: Option<usize>, model: &GanttSettings) -> Option<Item> {
    let members = |row: usize| rows.get(row).into_iter().flatten().copied().filter(move |&at| Some(at) != skip);
    let line = [trial.from, trial.to];
    if !members(row).all(|other| clear(&items[other], trial, model)) || !hung_in(rows, items, row, skip).all(|span| apart(span, line, model)) {
        return None;
    }
    let Some((_, span)) = trial.hung else { return Some(trial.clone()) };
    let crosses = |row: usize| members(row).any(|other| !apart([items[other].from, items[other].to], span, model));
    let taken = |row: usize| hung_in(rows, items, row, skip).any(|other| !apart(other, span, model));
    let mut steps: Box<dyn Iterator<Item = usize>> = match trial.place {
        LabelPlace::Below => Box::new(row + 1..),
        _ => Box::new((0..row).rev()),
    };
    // A row not made yet may already hold a label of another item placed under the last row.
    let lane = steps.find(|&lane| crosses(lane) || !taken(lane))?;
    (!crosses(lane)).then(|| Item { hung: Some((lane, span)), ..trial.clone() })
}

/// The places of an item to try in a row: a label after the item before it in its row that stands under it — a
/// stair of labels — makes this one try under its shape first.
fn ordered(trials: &[Item], row: &[usize], items: &[Item], model: &GanttSettings) -> Vec<Item> {
    let Some(first) = trials.first() else { return Vec::new() };
    let previous = row.iter().map(|&other| &items[other]).filter(|other| other.right <= first.left + TOUCH).max_by(|a, b| a.right.total_cmp(&b.right));
    let stair = previous.is_some_and(|previous| previous.place == LabelPlace::Below && first.left - previous.right <= STAIR_GAPS * model.row_gap_pixels);
    let mut ordered = trials.to_vec();
    if stair {
        ordered.sort_by_key(|trial| trial.place != LabelPlace::Below);
    }
    ordered
}

/// An item of a row whose label after it moves to another of its places — under it, before it, over it — to make
/// room on the line for `trials`, the first that fits then, under its shape first: the row, the index of the item
/// moved and its new place, the trial.
fn room_by_moving(rows: &[Vec<usize>], among: &[usize], trials: &[Item], items: &mut [Item], model: &GanttSettings) -> Option<(usize, usize, Item, Item)> {
    let rank = |place: LabelPlace| [LabelPlace::Below, LabelPlace::Before, LabelPlace::Above].iter().position(|own| *own == place);
    let mut trials = trials.to_vec();
    trials.sort_by_key(|trial| trial.place != LabelPlace::Below);
    for &row in among {
        let after: Vec<usize> = rows[row].iter().copied().filter(|&other| items[other].place == LabelPlace::After).collect();
        for other in after {
            // The label of a milestone stays beside it: it moves before it, never under or over it.
            let beside = items[other].shape == GanttShape::Diamond;
            let mut places: Vec<(LabelPlace, Label, bool)> =
                items[other].places.iter().filter(|place| rank(place.0).is_some() && (!beside || place.0 == LabelPlace::Before)).cloned().collect();
            places.sort_by_key(|place| rank(place.0));
            for place in &places {
                let Some(moved) = placed_in(rows, items, row, &items[other].at(place, model), Some(other), model) else { continue };
                // The trial is tried with the item moved, then the item is put back as it was.
                let kept = std::mem::replace(&mut items[other], moved.clone());
                let trial = trials.iter().find_map(|trial| placed_in(rows, items, row, trial, None, model));
                items[other] = kept;
                if let Some(trial) = trial {
                    return Some((row, other, moved, trial));
                }
            }
        }
    }
    None
}

/// The rows of a band: the items in the order of their days, each into the topmost row where one of the places of
/// its label fits, the first that fits — after, before, under, over its shape —; else into a row where the label
/// after another item moves to make room; else into a new row with its label at its first place. A label under or
/// over a shape takes its own place in a row, as a bar does: the rest of that row stays free for other items. An
/// item that follows another in a flow (`follows`, by node) goes after it: into its row, else the row under it,
/// else a new row right under it.
fn pack(band: &[usize], items: &mut [Item], follows: &HashMap<usize, usize>, model: &GanttSettings) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = band.to_vec();
    order.sort_by_key(|&index| (items[index].first, items[index].last.unwrap_or(items[index].first), items[index].node));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for at in order {
        let trials: Vec<Item> = items[at].places.iter().map(|place| items[at].at(place, model)).collect();
        let before = follows.get(&items[at].node).and_then(|node| rows.iter().position(|row| row.iter().any(|&other| items[other].node == *node)));
        let among: Vec<usize> = match before {
            Some(row) => (row..rows.len().min(row + 2)).collect(),
            None => (0..rows.len()).collect(),
        };
        // The label of a milestone stands beside it wherever it can, in a new row if need be; under or over it only
        // when no row has room beside it.
        let milestone = items[at].shape == GanttShape::Diamond;
        let beside: Vec<Item> = trials.iter().filter(|trial| matches!(trial.place, LabelPlace::After | LabelPlace::Before)).cloned().collect();
        let found = match milestone && !beside.is_empty() {
            true => [LabelPlace::After, LabelPlace::Before].iter().find_map(|place| {
                among.iter().find_map(|&row| trials.iter().filter(|trial| trial.place == *place).find_map(|trial| placed_in(&rows, items, row, trial, None, model)).map(|trial| (row, trial)))
            }),
            false => among.iter().find_map(|&row| ordered(&trials, &rows[row], items, model).iter().find_map(|trial| placed_in(&rows, items, row, trial, None, model)).map(|trial| (row, trial))),
        };
        let trials = if milestone && !beside.is_empty() { beside } else { trials };
        let (row, trial) = match found {
            Some(found) => found,
            None => match room_by_moving(&rows, &among, &trials, items, model) {
                Some((row, other, moved, trial)) => {
                    items[other] = moved;
                    grow_for(&mut rows, &items[other]);
                    (row, trial)
                }
                None => {
                    // A new row: right under the node before it in its flow when no label stands across that edge.
                    let edge = before.map(|row| row + 1).filter(|&edge| {
                        !rows.iter().enumerate().any(|(own, members)| members.iter().any(|&other| items[other].hung.is_some_and(|(lane, _)| (own < edge) != (lane < edge))))
                    });
                    let row = edge.unwrap_or(rows.len());
                    rows.insert(row, Vec::new());
                    for item in rows.iter().flatten().copied().collect::<Vec<_>>() {
                        if let Some((lane, span)) = items[item].hung.filter(|(lane, _)| *lane >= row) {
                            items[item].hung = Some((lane + 1, span));
                        }
                    }
                    let trial = trials.iter().find_map(|trial| placed_in(&rows, items, row, trial, None, model)).unwrap_or_else(|| trials[0].clone());
                    (row, trial)
                }
            },
        };
        items[at] = trial;
        grow_for(&mut rows, &items[at]);
        rows[row].push(at);
    }
    rows
}

/// The rows grow to hold the row of a label under the last of them.
fn grow_for(rows: &mut Vec<Vec<usize>>, item: &Item) {
    if let Some((lane, _)) = item.hung {
        while rows.len() <= lane {
            rows.push(Vec::new());
        }
    }
}

/// A bar back to back with a bar before it in its row takes the point of that bar into the notch of its start.
fn notch_backs(rows: &[Vec<usize>], items: &mut [Item]) {
    for row in rows {
        let notched: Vec<usize> = row
            .iter()
            .copied()
            .filter(|&at| items[at].open_start && row.iter().any(|&other| items[other].open_end && (items[other].right - items[at].left).abs() < TOUCH))
            .collect();
        for at in notched {
            if let GanttShape::Bar { notch, .. } = &mut items[at].shape {
                *notch = true;
            }
        }
    }
}

/// The height of a bar of so many lines of text.
fn line_height(lines: usize, model: &GanttSettings) -> f64 {
    model.bar_line_pixels + lines.saturating_sub(1) as f64 * model.label_line_step_pixels
}

/// The height of rows stacked with their gaps.
fn stacked(heights: &[f64], model: &GanttSettings) -> f64 {
    heights.iter().sum::<f64>() + heights.len().saturating_sub(1) as f64 * model.row_gap_pixels
}

/// The box of a label of so many lines centred on `middle`.
fn label_box(x: f64, width: f64, lines: usize, middle: f64, model: &GanttSettings) -> TextBoxGeometry {
    let height = text_height(lines, model);
    TextBoxGeometry { x: round(x), y: round(middle - height / 2.0), width: round(width), height: round(height), size: model.label_font_pixels }
}

/// What a Gantt chart tells its command: how many works, milestones, rows and periods it has.
pub(crate) struct Counts {
    pub works: usize,
    pub milestones: usize,
    pub rows: usize,
    pub periods: usize,
}

impl Counts {
    pub(crate) fn of(geometry: &GeometryFile) -> Counts {
        let gantt = geometry.gantt.as_ref();
        let items = gantt.map(|gantt| gantt.items.as_slice()).unwrap_or_default();
        let works = items.iter().filter(|item| matches!(item.shape, GanttShape::Bar { .. })).count();
        let mut rows: Vec<f64> = geometry.nodes.iter().map(|node| round(node.y + node.height / 2.0)).collect();
        rows.sort_by(f64::total_cmp);
        rows.dedup();
        Counts { works, milestones: items.len() - works, rows: rows.len(), periods: gantt.map_or(0, |gantt| gantt.periods.len()) }
    }
}

/// What every layout of a chart shares: the spec, its bands, the scale with its first and last day, the columns on
/// the left.
struct Sheet<'a> {
    spec: &'a DiagramSpec,
    model: &'a GanttSettings,
    bands: Bands<'a>,
    scale: Scale,
    first: i64,
    last: i64,
    margin: f64,
    outer_column: f64,
    label_column: f64,
    /// The side of the picture of a group, as of a node.
    group_picture: f64,
}

/// Every node in the scale, left to right: its shape and its label — inside its bar on `lines` lines at most, else
/// beside its shape on as few lines as fit the room of an outside label. The warnings name the nodes left out and
/// the labels cut.
fn items_of(sheet: &Sheet, lines: usize, warnings: &mut Vec<String>) -> Vec<Item> {
    let (model, scale, first, last) = (sheet.model, &sheet.scale, sheet.first, sheet.last);
    let (chart_left, chart_right) = (scale.left, scale.right());
    let font = model.label_font_pixels;
    let mut items = Vec::new();
    for (index, node) in sheet.spec.nodes.iter().enumerate() {
        let start = node.start.as_deref().and_then(start_of).expect("a valid Gantt node has a start");
        let end = node.end.as_deref().and_then(end_of);
        let at = match end {
            Some(_) => start,
            None => node.start.as_deref().and_then(point_of).expect("a valid Gantt node has a start"),
        };
        let outside = match end {
            Some(end) => end <= first || start >= last,
            None => at < first || at >= last,
        };
        if outside {
            warnings.push(format!("node {}: its days lie outside the scale: it is not drawn", node.id));
            continue;
        }
        let variants = label_variants(&node.name, font, model.label_lines_max);
        let lead = if node.picture.is_some() { model.picture_pixels + model.label_gap_pixels } else { 0.0 };
        let (shape, left, right, inside) = match end {
            Some(end) => {
                // A bar beyond the scale stands out of it and is cut there.
                let (cut_left, cut_right) = (start < first, end > last);
                let overhang = model.cut_overhang_pixels;
                let shift = model.bar_shift_pixels;
                let mut left = if cut_left { chart_left - overhang } else { scale.x(start) + shift };
                let mut right = if cut_right { chart_right + overhang } else { scale.x(end) + shift };
                if right - left < model.bar_min_pixels {
                    right = left + model.bar_min_pixels;
                    if right > chart_right && !cut_right {
                        (left, right) = (chart_right - model.bar_min_pixels, chart_right);
                    }
                }
                let point = model.point_pixels.min((right - left) * POINT_SHARE);
                // The room of a notched bar: a bar learns whether it is notched once it is in its row.
                let start = if cut_left { [0.0, overhang] } else { [point, 0.0] };
                let end = if cut_right { [0.0, overhang] } else { [point, 0.0] };
                let inside = label_variants(&node.name, font, lines)
                    .into_iter()
                    .find(|variant| fits_inside(&variant.lines, right - left, start, end, lead, model))
                    .map(|variant| Label { width: variant.width, lines: variant.lines });
                (GanttShape::Bar { point: round(point), notch: false, cut_left, cut_right }, left, right, inside)
            }
            None => {
                let half = model.bar_line_pixels / 2.0;
                let middle = scale.x(at).clamp(chart_left + half, chart_right - half);
                (GanttShape::Diamond, middle - half, middle + half, None)
            }
        };
        // A label that does not fit its shape stands after it, else before it, else under or over it, as the chart
        // has room: a label beside its shape takes no room of the row. One that fits nowhere is cut where it has
        // most room, with a warning.
        let places = match inside {
            Some(label) => vec![(LabelPlace::Inside, label, false)],
            None => {
                let room = model.outside_label_width_pixels;
                let after = chart_right - right - model.label_gap_pixels - lead;
                let before = left - model.label_gap_pixels - chart_left - lead;
                let below = chart_right - chart_left - lead;
                // Beside the shape a label takes as many lines as fit the room up to the edge of the chart.
                let places: Vec<(LabelPlace, Label, bool)> = [(LabelPlace::After, after), (LabelPlace::Before, before), (LabelPlace::Below, below), (LabelPlace::Above, below)]
                    .into_iter()
                    .filter_map(|(place, side)| fitting(&variants, room.min(side)).map(|label| (place, label, false)))
                    .collect();
                match places.is_empty() {
                    false => places,
                    true => {
                        warnings.push(format!("node {}: its label does not fit and is cut with …: shorten it", node.id));
                        let (place, side) = if after >= below { (LabelPlace::After, after) } else { (LabelPlace::Below, below) };
                        vec![(place, cut_to(&variants, side.min(room).max(font), font), true)]
                    }
                }
            }
        };
        let item = Item {
            node: index,
            first: at,
            last: end,
            shape,
            left,
            right,
            edge: chart_right,
            picture: node.picture.clone(),
            lead,
            label: places[0].1.clone(),
            place: places[0].0,
            cut: places[0].2,
            places: Vec::new(),
            from: left,
            to: right,
            hung: None,
            open_end: false,
            open_start: false,
            band: 0,
            row: 0,
        };
        items.push(Item { places: places.clone(), ..item.at(&places[0], model) });
    }
    items
}

impl Item {
    /// The left edge of a label under or over the shape: that of the shape, of its part inside the scale for a bar cut
    /// there, moved left as far as the label of `width` needs to end inside the chart.
    fn below_x(&self, width: f64, model: &GanttSettings) -> f64 {
        let left = match self.shape {
            GanttShape::Bar { cut_left: true, .. } => self.left + model.cut_overhang_pixels,
            _ => self.left,
        };
        left.min(self.edge - width)
    }
}

/// The height of a label of so many lines.
fn text_height(lines: usize, model: &GanttSettings) -> f64 {
    model.label_font_pixels * LINE_BOX + lines.saturating_sub(1) as f64 * model.label_line_step_pixels
}

/// A chart laid out: its items in their rows, the bands, the top and the bottom of every row, the lanes between the
/// rows, the bottom of the chart, the height of every bar and the most lines of a label inside one.
struct Layout {
    items: Vec<Item>,
    bands: Vec<BandGeometry>,
    boxes: Vec<Vec<[f64; 2]>>,
    lanes: Vec<f64>,
    bottom: f64,
    bar_height: f64,
    lines: usize,
    warnings: Vec<String>,
}

/// The chart with the labels inside the bars on `lines` lines at most. Every bar is as high as the tallest label
/// inside a bar needs; a diamond is one line high, and a row of milestones alone too. A label beside its shape is
/// centred on its row and may stand out of it over free space; where it would cover another node or label, or
/// leave its band, its row grows to hold it.
fn lay_out(sheet: &Sheet, lines: usize) -> Layout {
    let model = sheet.model;
    let mut warnings = Vec::new();
    let mut items = items_of(sheet, lines, &mut warnings);
    let item_of: HashMap<usize, usize> = items.iter().enumerate().map(|(at, item)| (item.node, at)).collect();
    // The node each node follows in a flow.
    let node_at: HashMap<&str, usize> = sheet.spec.nodes.iter().enumerate().map(|(index, node)| (node.id.as_str(), index)).collect();
    let follows: HashMap<usize, usize> = sheet
        .spec
        .flows
        .iter()
        .flat_map(|flow| flow.items.windows(2).map(|pair| (node_at[pair[1].as_str()], node_at[pair[0].as_str()])))
        .collect();
    let mut rows: Vec<Vec<Vec<usize>>> = Vec::new();
    for (leaf, (_, _, nodes, _)) in sheet.bands.leaves.iter().enumerate() {
        let members: Vec<usize> = nodes.iter().filter_map(|node| item_of.get(node).copied()).collect();
        let band = pack(&members, &mut items, &follows, model);
        notch_backs(&band, &mut items);
        for (row, members) in band.iter().enumerate() {
            for &at in members {
                (items[at].band, items[at].row) = (leaf, row);
            }
        }
        rows.push(band);
    }
    // A picture inside a bar takes two lines of it.
    let used = items
        .iter()
        .filter(|item| item.place == LabelPlace::Inside)
        .map(|item| if item.lead > 0.0 { item.label.lines.len().max(PICTURE_LINES) } else { item.label.lines.len() })
        .max()
        .unwrap_or(1)
        .max(1);
    let bar_height = line_height(used, model);
    // A row is as high as its shapes — every bar as high as the others, a diamond one line — and the labels that
    // stand in it, under or over the shapes of the rows next to it.
    let mut heights: Vec<Vec<f64>> = rows
        .iter()
        .map(|band| {
            (0..band.len())
                .map(|row| {
                    let shapes = band[row].iter().map(|&at| match items[at].shape {
                        GanttShape::Bar { .. } => bar_height,
                        GanttShape::Diamond => model.bar_line_pixels,
                    });
                    let labels = band.iter().flatten().filter(|&&at| items[at].hung.is_some_and(|(lane, _)| lane == row)).map(|&at| block_height(&items[at], model));
                    shapes.chain(labels).fold(0.0, f64::max)
                })
                .collect()
        })
        .collect();
    loop {
        let (bands, boxes, lanes, bottom) = place(sheet, &heights);
        let drawn: Vec<(Area, Option<Area>)> = items
            .iter()
            .map(|item| {
                let (shape, label, picture) = drawn_at(item, &boxes[item.band], bar_height, model);
                let label = picture.map_or(label.area(), |picture| union(label.area(), picture_rect(&picture)));
                (shape, (item.place != LabelPlace::Inside).then_some(label))
            })
            .collect();
        let mut grown = false;
        for (at, item) in items.iter().enumerate() {
            let Some(label) = drawn[at].1.filter(|_| matches!(item.place, LabelPlace::After | LabelPlace::Before)) else { continue };
            let band = &bands[item.band];
            let leaves = label[1] < band.y - SLIVER || label[3] > band.y + band.height + SLIVER;
            let covers = drawn
                .iter()
                .enumerate()
                .any(|(other, (shape, other_label))| other != at && (overlaps(label, *shape) || other_label.is_some_and(|other_label| overlaps(label, other_label))));
            let need = label[3] - label[1];
            if (leaves || covers) && heights[item.band][item.row] < need - SLIVER {
                heights[item.band][item.row] = need;
                grown = true;
            }
        }
        if !grown {
            return Layout { items, bands, boxes, lanes, bottom, bar_height, lines: used, warnings };
        }
    }
}

/// The room of the label and the description of a group in its column, beside its picture.
fn group_room(sheet: &Sheet, container: &Option<&SpecContainer>) -> f64 {
    let beside = if container.is_some_and(|container| container.picture.is_some()) { sheet.group_picture + text::NODE_PICTURE_PAD } else { 0.0 };
    sheet.label_column - 2.0 * sheet.model.band_padding_pixels - beside
}

/// The bands top to bottom with the rows of `heights` in each; the outer groups around their bands; the top and the
/// bottom of every row, the lanes between the rows and the bands, the bottom of the chart.
fn place(sheet: &Sheet, heights: &[Vec<f64>]) -> (Vec<BandGeometry>, Vec<Vec<[f64; 2]>>, Vec<f64>, f64) {
    let model = sheet.model;
    let (margin, outer_column) = (sheet.margin, sheet.outer_column);
    let pad = model.band_padding_pixels;
    let chart_right = sheet.scale.right();
    let group_step = model.group_font_pixels + model.group_line_gap_pixels;
    let mut y = margin + model.header_height_pixels;
    let mut bands: Vec<BandGeometry> = Vec::new();
    let mut boxes: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut lanes: Vec<f64> = Vec::new();
    for (leaf, (container, depth, _, outer)) in sheet.bands.leaves.iter().enumerate() {
        let rows_height = stacked(&heights[leaf], model);
        let picture = container.and_then(|container| container.picture.clone());
        let beside = if picture.is_some() { sheet.group_picture + text::NODE_PICTURE_PAD } else { 0.0 };
        let room = group_room(sheet, container);
        let (label, lines) = match container {
            Some(container) => {
                let variants = label_variants(&group_label(container), model.group_font_pixels, model.group_label_lines_max);
                let label = fitting(&variants, room).unwrap_or_else(|| cut_to(&variants, room, model.group_font_pixels));
                (Some(label.clone()), label.lines)
            }
            None => (None, Vec::new()),
        };
        // The description: a paragraph under the label, as wide as the column.
        let (font, step) = (model.label_font_pixels, model.label_line_step_pixels);
        let description_lines = container.and_then(|container| container.description.as_deref()).map_or(Vec::new(), |text| text::wrap_words(text, room, font));
        let name_height = if lines.is_empty() { 0.0 } else { model.group_font_pixels * LINE_BOX + (lines.len() - 1) as f64 * group_step };
        let description_height = match description_lines.len() {
            0 => 0.0,
            count => model.description_gap_pixels + font * LINE_BOX + (count - 1) as f64 * step,
        };
        let label_height = name_height + description_height;
        let picture_height = if picture.is_some() { sheet.group_picture } else { 0.0 };
        let mut inner = rows_height.max(label_height).max(picture_height).max(model.bar_line_pixels);
        // The last band of an outer group grows when the turned label is longer than the bands of its group.
        if let Some(outer) = outer
            && sheet.bands.outers[*outer].2 == leaf
        {
            let (top_container, first_leaf, _) = sheet.bands.outers[*outer];
            let start = bands.get(first_leaf).map_or(y, |band| band.y);
            let needed = text::text_width(&group_label(top_container), model.group_font_pixels) + 2.0 * pad;
            let height = y + inner + 2.0 * pad + if leaf + 1 == sheet.bands.leaves.len() { model.today_mark_pixels } else { 0.0 } - start;
            if height < needed {
                inner += needed - height;
            }
        }
        // The last band leaves room under its rows for the triangle at the foot of the today line.
        let below = if leaf + 1 == sheet.bands.leaves.len() { model.today_mark_pixels } else { 0.0 };
        let height = inner + 2.0 * pad + below;
        let x = if outer.is_some() { margin + outer_column } else { margin };
        let middle = y + (height - below) / 2.0;
        bands.push(BandGeometry {
            container: container.map(|container| container.id.clone()),
            depth: *depth,
            x: round(x),
            y: round(y),
            width: round(chart_right - x),
            height: round(height),
            tint: (leaf % 2) as u8,
            turned: false,
            label: label.map(|label| TextBoxGeometry {
                x: round(margin + outer_column + pad + beside),
                y: round(middle - label_height / 2.0),
                width: round(label.width),
                height: round(name_height),
                size: model.group_font_pixels,
            }),
            lines,
            description: (!description_lines.is_empty()).then(|| TextBoxGeometry {
                x: round(margin + outer_column + pad + beside),
                y: round(middle - label_height / 2.0 + name_height + model.description_gap_pixels),
                width: round(widest(&description_lines, font)),
                height: round(description_height - model.description_gap_pixels),
                size: font,
            }),
            description_lines,
            picture: picture.map(|name| PictureGeometry {
                name,
                x: round(margin + outer_column + pad),
                y: round(middle - sheet.group_picture / 2.0),
                size: sheet.group_picture,
            }),
            href: container.and_then(|container| container.href.clone()),
            hint: container.and_then(|container| container.hint.clone()),
        });
        let band = &bands[leaf];
        let mut top = band.y + (band.height - below - rows_height) / 2.0;
        let mut rows = Vec::new();
        for &height in &heights[leaf] {
            rows.push([top, top + height]);
            top += height + model.row_gap_pixels;
            lanes.push(top - model.row_gap_pixels / 2.0);
        }
        lanes.pop();
        boxes.push(rows);
        lanes.push(y);
        y += height;
    }
    lanes.push(y);
    for (index, (container, first_leaf, last_leaf)) in sheet.bands.outers.iter().enumerate() {
        let (top, end) = (bands[*first_leaf].y, bands[*last_leaf].y + bands[*last_leaf].height);
        let text = group_label(container);
        let width = text::text_width(&text, model.group_font_pixels);
        let middle = (top + end) / 2.0;
        bands.push(BandGeometry {
            container: Some(container.id.clone()),
            depth: 0,
            x: margin,
            y: top,
            width: outer_column,
            height: round(end - top),
            tint: (index % 2) as u8,
            turned: true,
            // The box of the turned label stands upright, as it is drawn.
            label: Some(TextBoxGeometry {
                x: round(margin + (outer_column - model.group_font_pixels * LINE_BOX) / 2.0),
                y: round(middle - width / 2.0),
                width: round(model.group_font_pixels * LINE_BOX),
                height: round(width),
                size: model.group_font_pixels,
            }),
            lines: vec![text],
            description: None,
            description_lines: Vec::new(),
            picture: None,
            href: container.href.clone(),
            hint: container.hint.clone(),
        });
    }
    lanes.sort_by(f64::total_cmp);
    (bands, boxes, lanes, y)
}

/// The box of the shape of an item in a row whose middle is `middle` — a bar `bar_height` high, a diamond one line
/// high — and the box of its label.
/// The height of the label of an item with its picture.
fn block_height(item: &Item, model: &GanttSettings) -> f64 {
    let text = text_height(item.label.lines.len(), model);
    if item.lead > 0.0 { text.max(model.picture_pixels) } else { text }
}

/// The box of the shape of an item in the middle of its row — a bar `bar_height` high, a diamond one line high —, the
/// box of its label, and its picture before the label. A label under the shape stands at the top of its row, one
/// over the shape at the foot of its row. `rows` — the top and the bottom of every row of the band of the item.
fn drawn_at(item: &Item, rows: &[[f64; 2]], bar_height: f64, model: &GanttSettings) -> (Area, TextBoxGeometry, Option<PictureGeometry>) {
    let [line_top, line_bottom] = rows[item.row];
    let middle = (line_top + line_bottom) / 2.0;
    let lane = item.hung.map_or([line_top, line_bottom], |(lane, _)| rows[lane]);
    let height = match item.shape {
        GanttShape::Bar { .. } => bar_height,
        GanttShape::Diamond => model.bar_line_pixels,
    };
    let (x, block_middle) = match (item.place, item.shape) {
        (LabelPlace::Inside, GanttShape::Bar { point, notch, cut_left, .. }) => {
            (item.left + if notch { point } else if cut_left { model.cut_overhang_pixels } else { 0.0 } + model.label_inset_pixels, middle)
        }
        (LabelPlace::Below, _) => (item.below_x(item.lead + item.label.width, model), lane[0] + block_height(item, model) / 2.0),
        (LabelPlace::Above, _) => (item.below_x(item.lead + item.label.width, model), lane[1] - block_height(item, model) / 2.0),
        (LabelPlace::Before, _) => (item.left - model.label_gap_pixels - item.lead - item.label.width, middle),
        _ => (item.right + model.label_gap_pixels, middle),
    };
    let top = round(middle - height / 2.0);
    let shape = [round(item.left), top, round(item.right), top + round(height)];
    let label = label_box(x + item.lead, item.label.width, item.label.lines.len(), block_middle, model);
    let size = model.picture_pixels;
    let picture = item.picture.as_ref().map(|name| PictureGeometry { name: name.clone(), x: round(x), y: round(block_middle - size / 2.0), size });
    (shape, label, picture)
}

fn picture_rect(picture: &PictureGeometry) -> Area {
    area(picture.x, picture.y, picture.size, picture.size)
}

/// A chart fits its page: no taller than the page of its width.
fn on_page(geometry: &GeometryFile, model: &GanttSettings) -> bool {
    geometry.view_box[1] <= geometry.view_box[0] / model.page_aspect + TOUCH
}

/// The planned nodes whose days are over by today: a hint to the author that their status may be out of date.
pub(crate) fn stale_hints(spec: &DiagramSpec, drawn_on: i64) -> Vec<String> {
    let now = spec.today.as_deref().and_then(point_of).unwrap_or(drawn_on);
    spec.nodes
        .iter()
        .filter(|node| node.status() == DEFAULT_STATUS)
        .filter_map(|node| {
            let over = match node.end.as_deref() {
                Some(end) => end_of(end)? <= now,
                None => point_of(node.start.as_deref()?)? < now,
            };
            over.then(|| format!("node {}: planned, but its days are over by today — its status may need an update", node.id))
        })
        .collect()
}

/// The geometry of a Gantt chart and the warnings about it. `drawn_on` — the today of a spec that fixes none. The
/// labels inside the bars take as many lines as keep the chart on its page: every bar is as high as the tallest
/// of them, and a chart too tall for its page has bars of fewer lines, down to one.
pub(crate) fn build_gantt(spec: &DiagramSpec, spec_hash: &str, settings: &Settings, drawn_on: i64) -> Result<(GeometryFile, Vec<String>), String> {
    let model = &settings.gantt;
    let render = &settings.render;
    check_types(spec, render)?;
    let mut warnings = field_warnings(spec);
    let (first, last, spans) = scale_of(spec)?;
    let margin = render.canvas_margin_pixels;
    let pad = model.band_padding_pixels;

    // The columns on the left: the turned labels of the outer groups, then the labels of the groups.
    let bands = bands_of(spec);
    let widest_group = bands
        .leaves
        .iter()
        .filter_map(|(container, ..)| container.map(|container| text::text_width(&group_label(container), model.group_font_pixels)))
        .fold(0.0, f64::max);
    let outer_column = if bands.outers.is_empty() { 0.0 } else { model.outer_column_pixels };
    // A description takes the widest column: a paragraph wraps in it.
    let described = bands.leaves.iter().any(|(container, ..)| container.is_some_and(|container| container.description.is_some()));
    // A picture stands left of the label, as in a node: the column is as much wider.
    let group_picture = text::picture_side(settings.sizes.node_height_pixels);
    let pictured = bands.leaves.iter().any(|(container, ..)| container.is_some_and(|container| container.picture.is_some()));
    let label_column = match (described, widest_group > 0.0) {
        (true, _) => model.label_column_max_pixels,
        (false, true) => (widest_group + 2.0 * pad).min(model.label_column_max_pixels).ceil(),
        (false, false) => 0.0,
    } + if pictured { group_picture + text::NODE_PICTURE_PAD } else { 0.0 };
    let chart_left = margin + outer_column + label_column;
    // A bar cut at the right edge stands out of the scale: the scale leaves it room.
    let cut_right = spec.nodes.iter().any(|node| {
        let start = node.start.as_deref().and_then(start_of).unwrap_or(last);
        node.end.as_deref().and_then(end_of).is_some_and(|end| end > last && start < last)
    });
    let room = model.width_pixels - margin - chart_left - if cut_right { model.cut_overhang_pixels } else { 0.0 };
    let period_width = room / spans.len() as f64;
    // Every period holds its label with an inset on each side; a scale too fine for that does not fit.
    if let Some(period) = spans.iter().find(|period| text::text_width(&period.label, model.label_font_pixels) + 2.0 * model.label_inset_pixels > period_width) {
        return Err(format!(
            "scale: {} periods of {} pixels do not hold their labels — \"{}\" needs {}; choose a coarser unit or a shorter scale",
            spans.len(),
            round(period_width),
            period.label,
            round(text::text_width(&period.label, model.label_font_pixels) + 2.0 * model.label_inset_pixels)
        ));
    }
    let scale = Scale { periods: spans, left: chart_left, width: period_width };
    let sheet = Sheet { spec, model, bands, scale, first, last, margin, outer_column, label_column, group_picture };
    for (container, ..) in &sheet.bands.leaves {
        let Some(group) = container else { continue };
        let variants = label_variants(&group_label(group), model.group_font_pixels, model.group_label_lines_max);
        if fitting(&variants, group_room(&sheet, container)).is_none() {
            warnings.push(format!("container {}: its label does not fit its column and is cut with …: shorten it", group.id));
        }
    }

    // The most lines that keep the chart on its page; a chart too tall even at one line takes its lowest layout.
    let mut lines = model.label_lines_max.max(1);
    let mut chosen: Option<(GeometryFile, Vec<String>)> = None;
    loop {
        let layout = lay_out(&sheet, lines);
        let used = layout.lines;
        let drawn = draw(&sheet, layout, spec_hash, settings, drawn_on)?;
        let fits = on_page(&drawn.0, model);
        if fits || chosen.as_ref().is_none_or(|(lowest, _)| drawn.0.view_box[1] < lowest.view_box[1]) {
            chosen = Some(drawn);
        }
        if fits || used <= 1 {
            break;
        }
        lines = used - 1;
    }
    let (geometry, drawn_warnings) = chosen.expect("a chart is laid out at least once");
    warnings.extend(drawn_warnings);
    if !on_page(&geometry, model) {
        let rows = Counts::of(&geometry).rows;
        warnings.push(format!("the chart has {rows} rows: it is taller than an A4 landscape page at its width, even with bars of one line"));
    }
    Ok((geometry, warnings))
}

/// The geometry of a laid-out chart: its nodes, the arrows between them, the today line; with the warnings of the
/// layout and of the arrows.
fn draw(sheet: &Sheet, layout: Layout, spec_hash: &str, settings: &Settings, drawn_on: i64) -> Result<(GeometryFile, Vec<String>), String> {
    let (spec, model, render) = (sheet.spec, sheet.model, &settings.render);
    let Layout { items, bands, boxes, lanes, bottom, bar_height, mut warnings, .. } = layout;
    let (font, step, margin) = (model.label_font_pixels, model.label_line_step_pixels, sheet.margin);
    let (chart_left, chart_right) = (sheet.scale.left, sheet.scale.right());
    let header_y = margin;

    // Every node in the middle of its row.
    let mut nodes: Vec<NodeGeometry> = Vec::new();
    let mut placed: Vec<GanttItem> = Vec::new();
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&at| items[at].node);
    for &at in &order {
        let item = &items[at];
        let node = &spec.nodes[item.node];
        let ([left, y, right, bottom], label, picture) = drawn_at(item, &boxes[item.band], bar_height, model);
        nodes.push(NodeGeometry {
            id: node.id.clone(),
            node_type: node.node_type.clone(),
            lineage: node.lineage.clone(),
            x: left,
            y,
            width: round(right - left),
            height: round(bottom - y),
            name: TextLine { text: node.name.clone(), size: font },
            description: node.description.as_ref().map(|text| TextLine { text: text.clone(), size: font }),
            technology: None,
            icon: None,
            picture: None,
            href: node.href.clone(),
            hint: node.hint.clone(),
            line: node.line.unwrap_or_default(),
            corner: None,
            table: None,
            children: None,
            tags: None,
            text_room: None,
            volume: Volume::Flat,
        });
        let progress = node.progress.filter(|_| matches!(item.shape, GanttShape::Bar { .. })).map(|percent| percent / PERCENT);
        placed.push(GanttItem { node: node.id.clone(), shape: item.shape, label, lines: item.label.lines.clone(), place: item.place, cut: item.cut, picture, progress });
    }

    // The arrows, through the free space between the shapes and the labels.
    let obstacles: Vec<(usize, Area)> = nodes
        .iter()
        .zip(&placed)
        .enumerate()
        .flat_map(|(at, (node, item))| {
            let shape = (at, node.area());
            let label = (item.place != LabelPlace::Inside).then(|| (usize::MAX - at, item.label.area()));
            std::iter::once(shape).chain(label)
        })
        .collect();
    let at_of: HashMap<&str, usize> = nodes.iter().enumerate().map(|(at, node)| (node.id.as_str(), at)).collect();
    let mut shown = spec.clone();
    shown.relations.clear();
    let mut edges = Vec::new();
    for (index, relation) in spec.relations.iter().enumerate() {
        let id = spec.relation_id(index);
        let (Some(&source), Some(&target)) = (at_of.get(relation.from.as_str()), at_of.get(relation.to.as_str())) else {
            continue;
        };
        let (source_item, target_item) = (&items[order[source]], &items[order[target]]);
        // A milestone is reached on its day: a node may start on it.
        let early = match source_item.last {
            Some(end) => target_item.first < end,
            None => target_item.first < source_item.first.div_euclid(DAY) * DAY,
        };
        if early {
            warnings.push(format!("relation {id}: {} starts before {} ends", relation.to, relation.from));
        }
        let (points, clean) = route(source, target, &nodes, &placed, &obstacles, &lanes, [chart_left, chart_right], model);
        if !clean {
            warnings.push(format!("relation {id}: the arrow from {} to {} crosses a bar or a label", relation.from, relation.to));
        }
        shown.relations.push(relation.clone());
        edges.push(EdgeGeometry {
            id,
            lineage: relation.lineage.clone(),
            from: relation.from.clone(),
            to: relation.to.clone(),
            variant: "default".to_string(),
            line: relation.line.unwrap_or_default(),
            points,
            label: None,
            href: None,
            primary: false,
            signal: None,
            reply: None,
            hint: None,
            kind: None,
            lane: 0.0,
            fan: None,
        });
    }

    let (first, last) = (sheet.first, sheet.last);
    let scale = &sheet.scale;
    let now = spec.today.as_deref().and_then(point_of).unwrap_or(drawn_on);
    let today = (first <= now && now < last).then(|| TodayGeometry {
        x: round(scale.x(now)),
        top: round(header_y),
        bottom: round(bottom),
        moment: now,
    });
    let mut geometry = finish_geometry(&shown, spec_hash, nodes, Vec::new(), edges, Vec::new(), render, &settings.tags, Vec::new(), [chart_right, bottom])?;
    let (outer_column, label_column) = (sheet.outer_column, sheet.label_column);
    geometry.gantt = Some(GanttGeometry {
        periods: scale
            .periods
            .iter()
            .enumerate()
            .map(|(index, period)| PeriodGeometry {
                label: period.label.clone(),
                start: period.first,
                length: period.length,
                major: period.major || index == 0,
                x: round(chart_left + scale.width * index as f64),
                width: round(scale.width),
            })
            .collect(),
        header_y: round(header_y),
        header_height: model.header_height_pixels,
        left_columns: [(outer_column > 0.0).then_some([margin, outer_column]), (label_column > 0.0).then_some([margin + outer_column, label_column])]
            .into_iter()
            .flatten()
            .collect(),
        bands,
        items: placed,
        font,
        line_step: step,
        wave: model.cut_wave_pixels,
        today,
        today_fixed: spec.today.is_some(),
        today_width: model.today_width_pixels,
        today_mark: model.today_mark_pixels,
        group_line_step: model.group_font_pixels + model.group_line_gap_pixels,
        hover_fade: model.hover_fade,
    });
    Ok((geometry, warnings))
}

/// Two rectangles share more than a sliver: edges that meet after rounding do not count.
fn overlaps(a: Area, b: Area) -> bool {
    overlap(a, b) > SLIVER
}

/// How many shapes and labels an arrow crosses, its own ends left out.
fn hits(points: &[[f64; 2]], own: [usize; 2], obstacles: &[(usize, Area)]) -> usize {
    points
        .windows(2)
        .map(|piece| {
            let line = crate::svg::line_rect(piece[0], piece[1]);
            obstacles.iter().filter(|(owner, rect)| !own.contains(owner) && overlaps(line, *rect)).count()
        })
        .sum()
}

/// The arrow of a dependency: from the end of its source to the start of its target, of horizontal and vertical
/// pieces. Tried in turn — straight across a row; right, down a free column and right; right and down into the top
/// of the target; down from the end of the source and right; along a lane between rows — the first that crosses
/// nothing, else the one that crosses least. True — it crosses nothing.
#[allow(clippy::too_many_arguments)]
fn route(
    source: usize,
    target: usize,
    nodes: &[NodeGeometry],
    items: &[GanttItem],
    obstacles: &[(usize, Area)],
    lanes: &[f64],
    [left, right]: [f64; 2],
    model: &GanttSettings,
) -> (Vec<[f64; 2]>, bool) {
    let stub = model.arrow_stub_pixels;
    let (from, to) = (&nodes[source], &nodes[target]);
    let ends = |node: &NodeGeometry, item: &GanttItem| {
        let middle = node.y + node.height / 2.0;
        let (notch, tip) = match item.shape {
            GanttShape::Bar { point, notch, cut_right, .. } => (if notch { point } else { 0.0 }, if cut_right { 0.0 } else { point }),
            GanttShape::Diamond => (0.0, 0.0),
        };
        let edge_x = match item.shape {
            GanttShape::Bar { .. } => (node.x + node.width - tip - 2.0, node.x + notch + 2.0),
            GanttShape::Diamond => (node.x + node.width / 2.0, node.x + node.width / 2.0),
        };
        (middle, [node.x + node.width, middle], [node.x + notch, middle], edge_x)
    };
    let (source_y, exit, _, (source_edge, _)) = ends(from, &items[source]);
    let (target_y, _, entry, (_, target_edge)) = ends(to, &items[target]);
    let (source_top, source_bottom) = (from.y, from.y + from.height);
    let (target_top, target_bottom) = (to.y, to.y + to.height);
    let below = target_y > source_y;
    let mut candidates: Vec<Vec<[f64; 2]>> = Vec::new();
    // Two nodes of a row back to back, or a pixel apart: the arrow is the short link between them.
    if (source_y - target_y).abs() < TOUCH && entry[0] >= exit[0] {
        candidates.push(vec![exit, entry]);
    }
    if (source_y - target_y).abs() >= TOUCH {
        let mut x = exit[0] + stub;
        while x <= entry[0] - stub {
            candidates.push(vec![exit, [x, source_y], [x, target_y], entry]);
            x += 2.0;
        }
        // A milestone right after the end of its source hangs from it: the arrow drops into its top corner.
        let reach = if items[target].shape == GanttShape::Diamond { 0.0 } else { stub };
        if target_edge >= exit[0] + reach {
            let end_y = if below { target_top } else { target_bottom };
            candidates.push(vec![exit, [target_edge, source_y], [target_edge, end_y]]);
        }
        if entry[0] >= source_edge + stub {
            let start_y = if below { source_bottom } else { source_top };
            candidates.push(vec![[source_edge, start_y], [source_edge, target_y], entry]);
        }
    }
    // The lanes: between the rows next to the source and to the target.
    let lane_below = |y: f64| lanes.iter().copied().find(|&lane| lane > y);
    let lane_above = |y: f64| lanes.iter().rev().copied().find(|&lane| lane < y);
    let near = [
        if below { lane_below(source_bottom) } else { lane_above(source_top) },
        if below { lane_above(target_top) } else { lane_below(target_bottom) },
        if below { lane_above(source_top) } else { lane_below(source_bottom) },
    ];
    let back = (entry[0] - stub).max(left);
    for lane in near.into_iter().flatten() {
        let out = (exit[0] + stub).min(right);
        candidates.push(vec![exit, [out, source_y], [out, lane], [back, lane], [back, target_y], entry]);
        let start_y = if lane > source_y { source_bottom } else { source_top };
        candidates.push(vec![[source_edge, start_y], [source_edge, lane], [back, lane], [back, target_y], entry]);
    }
    let own = [source, target];
    let best = candidates
        .iter()
        .enumerate()
        .map(|(index, points)| (hits(points, own, obstacles), index))
        .min()
        .map(|(count, index)| (candidates[index].clone(), count));
    match best {
        Some((points, count)) => (points.iter().map(|&[x, y]| [round(x), round(y)]).collect(), count == 0),
        None => (vec![exit, entry], false),
    }
}

/// The rules of a neat chart, checked on its geometry: no shape or label over another, no arrow over a shape or a
/// label but its own ends, every label inside the chart and its band, every bar end on its day, no label cut.
pub(crate) fn check(spec: &DiagramSpec, geometry: &GeometryFile, model: &GanttSettings) -> Vec<String> {
    let Some(gantt) = &geometry.gantt else { return vec!["the geometry has no Gantt chart".to_string()] };
    let mut problems = Vec::new();
    let mut boxes: Vec<(String, Area)> = Vec::new();
    for (node, item) in geometry.nodes.iter().zip(&gantt.items) {
        boxes.push((format!("node {}", node.id), node.area()));
        if let Some(picture) = item.picture.as_ref().filter(|_| item.place != LabelPlace::Inside) {
            boxes.push((format!("the picture of {}", node.id), picture_rect(picture)));
        }
        if item.place != LabelPlace::Inside {
            boxes.push((format!("the label of {}", node.id), item.label.area()));
        } else if item.label.area()[2] > node.x + node.width + SLIVER {
            problems.push(format!("the label of {} leaves its bar", node.id));
        }
        if item.cut {
            problems.push(format!("the label of {} is cut", node.id));
        }
    }
    for band in &gantt.bands {
        let group = band.container.as_deref().unwrap_or("");
        if let Some(label) = &band.label {
            boxes.push((format!("the label of group {group}"), label.area()));
        }
        if let Some(picture) = &band.picture {
            boxes.push((format!("the picture of group {group}"), picture_rect(picture)));
        }
        if let Some(description) = &band.description {
            boxes.push((format!("the description of group {group}"), description.area()));
            if description.y < band.y - SLIVER || description.y + description.height > band.y + band.height + SLIVER {
                problems.push(format!("the description of group {group} leaves its band"));
            }
        }
    }
    for period in &gantt.periods {
        let width = text::text_width(&period.label, gantt.font);
        boxes.push((format!("period {}", period.label), [period.x + (period.width - width) / 2.0, gantt.header_y, period.x + (period.width + width) / 2.0, gantt.header_y + gantt.header_height]));
    }
    // A diamond is drawn over a bar and may cover its end by `milestone_overlap_pixels`.
    let shape_of = |name: &str| {
        let id = name.strip_prefix("node ")?;
        let at = geometry.nodes.iter().position(|node| node.id == id)?;
        Some(gantt.items[at].shape == GanttShape::Diamond)
    };
    for (index, (name, rect)) in boxes.iter().enumerate() {
        for (other, other_rect) in &boxes[index + 1..] {
            let milestone_over_bar = matches!((shape_of(name), shape_of(other)), (Some(one), Some(two)) if one != two)
                && rect[2].min(other_rect[2]) - rect[0].max(other_rect[0]) <= model.milestone_overlap_pixels + TOUCH;
            if overlaps(*rect, *other_rect) && !milestone_over_bar {
                problems.push(format!("{name} overlaps {other}"));
            }
        }
    }
    for edge in &geometry.edges {
        let own = [format!("node {}", edge.from), format!("node {}", edge.to)];
        for piece in edge.points.windows(2) {
            let line = crate::svg::line_rect(piece[0], piece[1]);
            for (name, rect) in &boxes {
                if !own.contains(name) && overlaps(line, *rect) {
                    problems.push(format!("the arrow of {} crosses {name}", edge.id));
                }
            }
        }
    }
    let chart = [gantt.periods[0].x, gantt.periods.last().map_or(0.0, |period| period.x + period.width)];
    let scale = Scale {
        periods: gantt.periods.iter().map(|period| Period { label: period.label.clone(), first: period.start, length: period.length, major: period.major }).collect(),
        left: chart[0],
        width: gantt.periods[0].width,
    };
    for (node, item) in geometry.nodes.iter().zip(&gantt.items) {
        let label = item.label.area();
        if label[0] < chart[0] - SLIVER || label[2] > chart[1] + SLIVER {
            problems.push(format!("the label of {} leaves the chart", node.id));
        }
        let band = gantt.bands.iter().find(|band| !band.turned && band.y <= node.y && node.y + node.height <= band.y + band.height + SLIVER);
        match band {
            Some(band) if label[1] < band.y - SLIVER || label[3] > band.y + band.height + SLIVER => {
                problems.push(format!("the label of {} leaves its band", node.id));
            }
            None => problems.push(format!("node {} leaves its band", node.id)),
            _ => {}
        }
        let Some(source) = spec.nodes.iter().find(|spec_node| spec_node.id == node.id) else { continue };
        let (Some(start), Some(end)) = (source.start.as_deref().and_then(start_of), source.end.as_deref().and_then(end_of)) else { continue };
        if let GanttShape::Bar { cut_left, cut_right, .. } = item.shape {
            let short = node.width <= model.bar_min_pixels + SLIVER;
            if !cut_left && !short && (node.x - model.bar_shift_pixels - scale.x(start)).abs() > TOUCH {
                problems.push(format!("the bar of {} does not start on its day", node.id));
            }
            if !cut_right && !short && (node.x + node.width - model.bar_shift_pixels - scale.x(end)).abs() > TOUCH {
                problems.push(format!("the bar of {} does not end on its day", node.id));
            }
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::spec_of;

    fn chart(json: &str) -> DiagramSpec {
        spec_of(json.as_bytes()).unwrap()
    }

    fn error(json: &str) -> String {
        spec_of(json.as_bytes()).unwrap_err()
    }

    fn drawn(json: &str) -> (GeometryFile, Vec<String>) {
        build_gantt(&chart(json), "hash", &Settings::for_tests(), point_of("2026-04-20").unwrap()).unwrap()
    }

    /// A chart of the works given as `id:start:end`, a milestone as `id:start:`, on a scale of 2026 by months.
    fn spec_with(nodes: &[(&str, &str, &str, &str)], extra: &str) -> String {
        let nodes: Vec<String> = nodes
            .iter()
            .map(|(id, name, start, end)| match end.is_empty() {
                true => format!(r#"{{"id":"{id}","name":"{name}","start":"{start}"}}"#),
                false => format!(r#"{{"id":"{id}","name":"{name}","start":"{start}","end":"{end}"}}"#),
            })
            .collect();
        format!(
            r#"{{"kind":"gantt","scale":[{{"start":"2026-01-01","end":"2026-12-31","unit":"months"}}],"today":"2026-04-20","nodes":[{}]{extra}}}"#,
            nodes.join(",")
        )
    }

    fn node<'a>(geometry: &'a GeometryFile, id: &str) -> &'a NodeGeometry {
        geometry.nodes.iter().find(|node| node.id == id).unwrap()
    }

    fn item<'a>(geometry: &'a GeometryFile, id: &str) -> &'a GanttItem {
        geometry.gantt.as_ref().unwrap().items.iter().find(|item| item.node == id).unwrap()
    }

    #[test]
    fn the_calendar_reads_days_that_exist() {
        assert_eq!(parse_day("1970-01-01"), Some(0));
        assert!(parse_day("2026-02-29").is_none());
        assert!(parse_day("2028-02-29").is_some());
        assert!(parse_day("2026-1-5").is_none());
        assert!(parse_day("2026-13-01").is_none());
        assert!(parse_day("2026-04-31").is_none());
        for number in -800..80_000 {
            let (year, month, date) = civil(number);
            assert_eq!(day_number(year, month, date), number);
            assert_eq!(parse_day(&format!("{year:04}-{month:02}-{date:02}")), Some(number));
        }
    }

    #[test]
    fn every_unit_names_its_periods() {
        let labels = |from: &str, to: &str, unit: Unit| {
            periods(start_of(from).unwrap(), end_of(to).unwrap(), unit).into_iter().map(|period| period.label).collect::<Vec<_>>()
        };
        assert_eq!(labels("2024-01-01", "2026-12-31", Unit::Years), ["2024", "2025", "2026"]);
        assert_eq!(labels("2026-01-01", "2027-06-30", Unit::Halves), ["H1.26", "H2.26", "H1.27"]);
        assert_eq!(labels("2026-01-01", "2026-12-31", Unit::Quarters), ["Q1.26", "Q2.26", "Q3.26", "Q4.26"]);
        let months = labels("2026-01-01", "2026-12-31", Unit::Months);
        assert_eq!((months.len(), months[0].as_str(), months[11].as_str()), (12, "01.26", "12.26"));
        // ISO weeks: 2026-12-28 is in week 53 of 2026, 2027-01-04 starts week 1 of 2027.
        assert_eq!(labels("2026-12-21", "2027-01-10", Unit::Weeks), ["W52.26", "W53.26", "W01.27"]);
        assert_eq!(labels("2026-03-30", "2026-04-02", Unit::Days), ["30.03", "31.03", "01.04", "02.04"]);
        assert_eq!(labels("2026-04-20T22:00", "2026-04-21T01:00", Unit::Hours), ["22:00", "23:00", "00:00"]);
        assert_eq!(point_of("2026-04-20"), Some(start_of("2026-04-20T12:00").unwrap()));
        assert_eq!(end_of("2026-04-20"), start_of("2026-04-21"));
        assert!(start_of("2026-04-20T24:00").is_none());
    }

    #[test]
    fn a_spec_without_a_scale_gets_about_ten_periods_from_its_nodes() {
        let labels = |nodes: &str| {
            let (.., spans) = scale_of(&chart(&format!(r#"{{"kind":"gantt","nodes":[{nodes}]}}"#))).unwrap();
            spans.into_iter().map(|period| period.label).collect::<Vec<_>>()
        };
        let months = labels(r#"{"id":"a","name":"A","start":"2026-01-05","end":"2026-03-20"},{"id":"m","name":"M","start":"2026-11-20"}"#);
        assert_eq!((months.len(), months[0].as_str(), months[10].as_str()), (11, "01.26", "11.26"));
        let days = labels(r#"{"id":"a","name":"A","start":"2026-04-06","end":"2026-04-14"}"#);
        assert_eq!(days.len(), 9);
        let years = labels(r#"{"id":"a","name":"A","start":"2020-03-01","end":"2031-06-30"}"#);
        assert_eq!((years.len(), years[0].as_str()), (12, "2020"));
        let hours = labels(r#"{"id":"a","name":"A","start":"2026-04-20T08:30","end":"2026-04-20T17:10"}"#);
        assert_eq!((hours.len(), hours[0].as_str()), (10, "08:00"));
    }

    #[test]
    fn a_scale_is_segments_back_to_back_each_on_the_edges_of_its_periods() {
        let node = r#""nodes":[{"id":"a","name":"A","start":"2026-02-01"}]"#;
        let scaled = |segments: &str| format!(r#"{{"kind":"gantt","scale":[{segments}],{node}}}"#);
        let combined = scaled(
            r#"{"start":"2026-01-01","end":"2026-12-31","unit":"months"},{"start":"2027-01-01","end":"2027-06-30","unit":"quarters"},{"start":"2027-07-01","end":"2027-12-31","unit":"halves"}"#,
        );
        let (_, last, spans) = scale_of(&chart(&combined)).unwrap();
        let labels: Vec<&str> = spans.iter().map(|period| period.label.as_str()).collect();
        assert_eq!(labels[11..], ["12.26", "Q1.27", "Q2.27", "H2.27"]);
        assert_eq!(last, start_of("2028-01-01").unwrap());
        assert!(error(&scaled(r#"{"start":"2026-01-01","end":"2026-06-30","unit":"months"},{"start":"2026-08-01","end":"2026-12-31","unit":"months"}"#))
            .contains("scale[1]: it starts at 2026-08-01, not right after scale[0] ends — at 2026-07-01"));
        assert!(error(&scaled(r#"{"start":"2026-02-01","end":"2026-12-31","unit":"quarters"}"#)).contains("scale[0]: start 2026-02-01 is not the start of a quarter"));
        assert!(error(&scaled(r#"{"start":"2026-01-05","end":"2026-01-10","unit":"weeks"}"#)).contains("scale[0]: end 2026-01-10 is not the end of a week"));
        assert!(error(&scaled(r#"{"start":"2026-01-01","end":"2026-12-31","unit":"progressive"}"#)).contains("years, halves, quarters, months, weeks, days or hours"));
        assert!(error(&scaled("")).contains("empty"));
        assert!(error(&format!(r#"{{"kind":"gantt","scale":{{"start":"2026-01-01","end":"2026-12-31","unit":"months"}},{node}}}"#)).contains("scale is a list of segments"));
        let hours = scaled(r#"{"start":"2026-04-20T08:00","end":"2026-04-20","unit":"hours"},{"start":"2026-04-21","end":"2026-04-23","unit":"days"}"#);
        assert_eq!(scale_of(&chart(&hours)).unwrap().2.len(), 16 + 3);
    }

    #[test]
    fn the_spec_is_refused_with_the_field_named() {
        let scale = r#""scale":[{"start":"2026-01-01","end":"2026-12-31","unit":"months"}]"#;
        let node = r#""nodes":[{"id":"a","name":"A","start":"2026-02-01"}]"#;
        assert!(spec_of(format!(r#"{{"kind":"gantt",{node}}}"#).as_bytes()).is_ok());
        assert!(error(&format!(r#"{{"kind":"gantt","scale":[{{"start":"2026-01-01","end":"2026-12-31"}}],{node}}}"#)).contains("scale[0]: unit"));
        assert!(error(&format!(r#"{{"kind":"gantt","scale":[{{"start":"2026-01-01","end":"2025-12-31","unit":"days"}}],{node}}}"#)).contains("before"));
        assert!(error(&format!(r#"{{"kind":"gantt",{scale},"nodes":[{{"id":"a","name":"A"}}]}}"#)).contains("node a: start"));
        assert!(error(&format!(r#"{{"kind":"gantt",{scale},"nodes":[{{"id":"a","name":"A","start":"2026-02-30"}}]}}"#)).contains("node a"));
        assert!(error(&format!(r#"{{"kind":"gantt",{scale},"nodes":[{{"id":"a","name":"A","start":"2026-02-03","end":"2026-02-01"}}]}}"#)).contains("node a: end is before start"));
        assert!(error(&format!(r#"{{"kind":"gantt",{scale},"nodes":[{{"id":"a","name":"A","start":"2026-02-03","type":"backend"}}]}}"#)).contains("off-track"));
        assert!(error(&format!(r#"{{"kind":"gantt",{scale},{node},"fans":[{{"id":"f"}}]}}"#)).contains("no fans"));
        assert!(error(&format!(r#"{{"kind":"gantt",{scale},{node},"style":{{"animation":"on"}}}}"#)).contains("face and shadow alone"));
        assert!(spec_of(format!(r#"{{"kind":"gantt",{scale},{node},"style":{{"face":"lit","shadow":"on"}}}}"#).as_bytes()).is_ok());
        let deep = r#""containers":[{"id":"x","contains":["y"]},{"id":"y","contains":["z"]},{"id":"z","contains":["a"]}]"#;
        assert!(error(&format!(r#"{{"kind":"gantt",{scale},{node},{deep}}}"#)).contains("container z"));
        let to_group = r#""containers":[{"id":"x","contains":["a"]}],"relations":[{"from":"a","to":"x"}]"#;
        assert!(error(&format!(r#"{{"kind":"gantt",{scale},{node},{to_group}}}"#)).contains("group"));
        assert_eq!(chart(&format!(r#"{{"kind":"gantt",{scale},{node}}}"#)).nodes[0].node_type, "planned");
    }

    #[test]
    fn works_in_turn_share_a_row_and_overlapping_works_do_not() {
        let (geometry, _) = drawn(&spec_with(
            &[("a", "Survey", "2026-01-05", "2026-02-27"), ("b", "Build", "2026-03-02", "2026-05-29"), ("c", "Test", "2026-02-02", "2026-04-30")],
            "",
        ));
        let (a, b, c) = (node(&geometry, "a"), node(&geometry, "b"), node(&geometry, "c"));
        assert_eq!(a.y, b.y);
        assert!(b.x >= a.x + a.width);
        assert!(c.y > a.y);
    }

    #[test]
    fn a_bar_stands_on_its_days() {
        let spec = spec_with(&[("a", "Survey of the docks", "2026-03-01", "2026-04-30")], "");
        let (geometry, _) = drawn(&spec);
        let periods = &geometry.gantt.as_ref().unwrap().periods;
        let a = node(&geometry, "a");
        // A bar stands a pixel right of its days: its edge does not merge with the edge of a period.
        assert!((a.x - (periods[2].x + 1.0)).abs() < 0.5);
        assert!((a.x + a.width - (periods[4].x + 1.0)).abs() < 0.5);
        assert!(check(&chart(&spec), &geometry, &Settings::for_tests().gantt).is_empty(), "{:?}", check(&chart(&spec), &geometry, &Settings::for_tests().gantt));
    }

    #[test]
    fn a_label_takes_the_fewest_lines_and_every_bar_is_as_high_as_the_tallest() {
        let long = "Overhaul of the jump drives and their cooling loops before the season";
        let (geometry, _) = drawn(&spec_with(&[("a", "Survey", "2026-01-01", "2026-08-31"), ("b", long, "2026-07-01", "2026-09-30")], ""));
        assert!(node(&geometry, "b").y > node(&geometry, "a").y);
        assert_eq!(item(&geometry, "a").lines.len(), 1);
        assert_eq!(item(&geometry, "a").place, LabelPlace::Inside);
        let b = item(&geometry, "b");
        assert_eq!(b.place, LabelPlace::Inside);
        assert!(b.lines.len() >= 2 && b.lines.len() <= 3, "{:?}", b.lines);
        assert_eq!(node(&geometry, "a").height, node(&geometry, "b").height);
        assert!(node(&geometry, "a").height > 14.0);
    }

    #[test]
    fn a_label_too_long_for_its_bar_stands_beside_it_or_under_it_and_keeps_its_room() {
        let alone = spec_with(&[("a", "Hull survey of the freighters of the outer docks", "2026-02-02", "2026-02-20")], "");
        assert_eq!(item(&drawn(&alone).0, "a").place, LabelPlace::After);
        // The next bar wants the room after it: the label moves under it, and both keep one row.
        let spec = spec_with(
            &[("a", "Hull survey of the freighters of the outer docks", "2026-02-02", "2026-02-20"), ("b", "Paint", "2026-03-02", "2026-06-30")],
            "",
        );
        let (geometry, _) = drawn(&spec);
        let (a, label) = (node(&geometry, "a"), &item(&geometry, "a").label);
        assert_eq!(item(&geometry, "a").place, LabelPlace::Below);
        assert_eq!(node(&geometry, "b").y, a.y);
        assert!(label.y >= a.y + a.height && label.x == a.x, "{label:?}");
        assert!(check(&chart(&spec), &geometry, &Settings::for_tests().gantt).is_empty(), "{:?}", check(&chart(&spec), &geometry, &Settings::for_tests().gantt));
        // Labels of short bars one after another stand one under another, each under its bar, as a stair.
        let chain = spec_with(
            &[
                ("a", "Dock inspection", "2026-03-02", "2026-03-06"),
                ("b", "Fire drill", "2026-03-09", "2026-03-12"),
                ("c", "Hull scan", "2026-03-13", "2026-03-16"),
                ("d", "Seal test", "2026-03-19", "2026-03-21"),
            ],
            "",
        )
        .replace(r#""unit":"months"}]"#, r#""unit":"months"}],"containers":[{"id":"x","label":"Checks","contains":["a","b","c","d"]}]"#);
        let (geometry, _) = drawn(&chain);
        let places: Vec<LabelPlace> = ["a", "b", "c", "d"].iter().map(|id| item(&geometry, id).place).collect();
        assert_eq!(places, [LabelPlace::Below; 4]);
        let labels: Vec<&TextBoxGeometry> = ["a", "b", "c", "d"].iter().map(|id| &item(&geometry, id).label).collect();
        assert!(labels.windows(2).all(|pair| pair[1].y > pair[0].y && pair[1].x > pair[0].x), "{labels:?}");
        assert!(["b", "c", "d"].iter().all(|id| node(&geometry, id).y == node(&geometry, "a").y));
        assert!(check(&chart(&chain), &geometry, &Settings::for_tests().gantt).is_empty(), "{:?}", check(&chart(&chain), &geometry, &Settings::for_tests().gantt));
        // At the right edge of the chart the label of a milestone stands before it when it fits after it on no lines.
        let edge = spec_with(&[("m", "Fleet ready for the trade season", "2026-12-30", "")], "");
        let (geometry, warnings) = drawn(&edge);
        let label = &item(&geometry, "m").label;
        assert_eq!(item(&geometry, "m").place, LabelPlace::Before);
        assert!(label.x + label.width <= node(&geometry, "m").x);
        assert!(warnings.is_empty(), "{warnings:?}");
        // A label too long for any place is cut, with a warning to shorten it.
        let long = "A label so long that it takes more than three lines of the widest label beside a shape and then more still";
        let (geometry, warnings) = drawn(&spec_with(&[("a", long, "2026-02-02", "2026-02-05")], ""));
        assert!(item(&geometry, "a").cut);
        assert!(warnings.iter().any(|warning| warning.contains("node a") && warning.contains("shorten it")), "{warnings:?}");
    }

    #[test]
    fn a_node_without_a_type_is_planned_and_named_in_the_legend() {
        let (geometry, _) = drawn(&spec_with(&[("a", "Survey", "2026-01-01", "2026-06-30")], ""));
        assert_eq!(node(&geometry, "a").node_type, "planned");
        assert_eq!(geometry.legend.as_ref().unwrap().items[0].node_type, "planned");
    }

    #[test]
    fn bars_at_the_edges_are_cut_and_a_node_outside_is_left_out() {
        let (geometry, warnings) = drawn(&spec_with(
            &[("a", "Early", "2025-11-01", "2026-02-28"), ("b", "Late", "2026-11-01", "2027-03-31"), ("c", "Gone", "2027-02-01", "2027-03-01")],
            "",
        ));
        assert!(matches!(item(&geometry, "a").shape, GanttShape::Bar { cut_left: true, cut_right: false, .. }));
        assert!(matches!(item(&geometry, "b").shape, GanttShape::Bar { cut_left: false, cut_right: true, .. }));
        // A cut bar stands out of the scale; the scale leaves room on the right for it.
        let periods = &geometry.gantt.as_ref().unwrap().periods;
        let (left, right) = (periods[0].x, periods[11].x + periods[11].width);
        assert_eq!(node(&geometry, "a").x, left - 6.0);
        assert_eq!(node(&geometry, "b").x + node(&geometry, "b").width, right + 6.0);
        assert!(right + 6.0 <= geometry.view_box[0] - 24.0 + 0.5, "{right} {:?}", geometry.view_box);
        assert!(geometry.nodes.iter().all(|node| node.id != "c"));
        assert!(warnings.iter().any(|warning| warning.contains("node c")));
    }

    #[test]
    fn a_scale_too_fine_for_its_labels_is_refused() {
        let spec = r#"{"kind":"gantt","scale":[{"start":"2026-01-01","end":"2026-03-31","unit":"days"}],"nodes":[{"id":"a","name":"A","start":"2026-01-05","end":"2026-01-09"}]}"#;
        let error = build_gantt(&chart(spec), "hash", &Settings::for_tests(), point_of("2026-04-20").unwrap()).unwrap_err();
        assert!(error.contains("90 periods") && error.contains("coarser"), "{error}");
    }

    #[test]
    fn the_progress_of_a_work_is_a_part_of_its_bar_and_a_milestone_has_none() {
        let spec = spec_with(&[("a", "Survey", "2026-01-05", "2026-06-26"), ("m", "Ready", "2026-07-01", "")], "")
            .replace(r#""end":"2026-06-26""#, r#""end":"2026-06-26","progress":40"#)
            .replace(r#""start":"2026-07-01""#, r#""start":"2026-07-01","progress":10"#);
        let (geometry, warnings) = drawn(&spec);
        assert_eq!(item(&geometry, "a").progress, Some(0.4));
        assert_eq!(item(&geometry, "m").progress, None);
        assert!(warnings.iter().any(|warning| warning.contains("node m") && warning.contains("progress")), "{warnings:?}");
        assert!(error(&spec.replace(r#""progress":40"#, r#""progress":140"#)).contains("node a: progress 140"));
    }

    #[test]
    fn a_node_that_follows_another_in_a_flow_goes_into_its_row_or_the_row_under_it() {
        let nodes = [("a", "Survey", "2026-01-05", "2026-02-27"), ("x", "Other", "2026-02-02", "2026-02-20"), ("b", "Build", "2026-03-02", "2026-05-29")];
        let (geometry, _) = drawn(&spec_with(&nodes, ""));
        assert_eq!(node(&geometry, "b").y, node(&geometry, "a").y);
        let (geometry, _) = drawn(&spec_with(&nodes, r#","flows":[{"id":"f","items":["x","b"]}]"#));
        assert_eq!(node(&geometry, "b").y, node(&geometry, "x").y);
        // No room in the row of the node before it: the row right under it.
        let crowded = [("a", "Survey", "2026-01-05", "2026-04-24"), ("x", "Other", "2026-02-02", "2026-02-20"), ("y", "Third", "2026-02-09", "2026-06-26"), ("b", "Build", "2026-03-02", "2026-05-29")];
        let (geometry, _) = drawn(&spec_with(&crowded, r#","flows":[{"id":"f","items":["a","b"]}]"#));
        let rows: Vec<f64> = ["a", "x", "y", "b"].iter().map(|id| node(&geometry, id).y).collect();
        assert!(rows[3] > rows[0] && rows[3] < rows[2], "{rows:?}");
        let single = spec_with(&nodes[..1], "");
        assert!(error(&single.replace("}]}", r#"}],"flows":[{"id":"f","kind":"row","items":["a","a2"]}]}"#)).contains("flow f"));
    }

    #[test]
    fn a_milestone_right_after_a_work_covers_its_point_in_its_row() {
        let spec = spec_with(&[("a", "Survey", "2026-01-05", "2026-03-31"), ("m", "Ready", "2026-04-01", "")], "");
        let (geometry, _) = drawn(&spec);
        let (a, m) = (node(&geometry, "a"), node(&geometry, "m"));
        assert_eq!(a.y + a.height / 2.0, m.y + m.height / 2.0);
        let cover = a.x + a.width - m.x;
        assert!(cover > 0.0 && cover <= 7.5, "{cover}");
        assert!(check(&chart(&spec), &geometry, &Settings::for_tests().gantt).is_empty(), "{:?}", check(&chart(&spec), &geometry, &Settings::for_tests().gantt));
    }

    #[test]
    fn a_label_under_a_bar_takes_its_own_place_and_leaves_the_rest_of_the_row_free() {
        let spec = spec_with(&[("a", "Dock inspection", "2026-03-02", "2026-03-05"), ("b", "Paint", "2026-03-06", "2026-06-30"), ("c", "Crane rails", "2026-05-01", "2026-09-30")], "");
        let (geometry, _) = drawn(&spec);
        assert_eq!(item(&geometry, "a").place, LabelPlace::Below);
        let label = &item(&geometry, "a").label;
        let c = node(&geometry, "c");
        // The work that overlaps the second bar stands in the row of the label, beside it.
        assert!(c.y < label.y + label.height && label.y < c.y + c.height, "{label:?} {:?}", (c.y, c.height));
        assert_eq!(Counts::of(&geometry).rows, 2);
        assert!(check(&chart(&spec), &geometry, &Settings::for_tests().gantt).is_empty(), "{:?}", check(&chart(&spec), &geometry, &Settings::for_tests().gantt));
    }

    #[test]
    fn a_milestone_keeps_its_label_after_it_and_wraps_it_to_the_edge_of_the_chart() {
        let spec = spec_with(&[("a", "Survey", "2026-01-05", "2026-03-31"), ("m", "Pilot licences renewed", "2026-04-01", ""), ("b", "Build", "2026-04-13", "2026-06-30")], "");
        let (geometry, _) = drawn(&spec);
        assert_eq!(item(&geometry, "m").place, LabelPlace::After);
        assert_ne!(node(&geometry, "b").y, node(&geometry, "m").y);
        let edge = spec_with(&[("m", "Navigators sworn in", "2026-12-10", "")], "");
        let (geometry, _) = drawn(&edge);
        assert_eq!((item(&geometry, "m").place, item(&geometry, "m").lines.len()), (LabelPlace::After, 2));
        assert!(check(&chart(&edge), &geometry, &Settings::for_tests().gantt).is_empty(), "{:?}", check(&chart(&edge), &geometry, &Settings::for_tests().gantt));
    }

    #[test]
    fn a_planned_node_whose_days_are_over_gets_a_hint() {
        let spec = chart(&spec_with(
            &[("a", "Survey", "2026-01-05", "2026-02-27"), ("m", "Ready", "2026-03-02", ""), ("b", "Build", "2026-03-02", "2026-05-29")],
            "",
        ));
        let hints = stale_hints(&spec, 0);
        assert_eq!(hints.len(), 2, "{hints:?}");
        assert!(hints[0].starts_with("node a: planned") && hints[1].starts_with("node m"));
    }

    #[test]
    fn pictures_stand_before_the_label_of_a_bar_and_left_of_the_label_of_a_group() {
        let spec = spec_with(&[("a", "Overhaul of the jump drives", "2026-01-05", "2026-06-26"), ("b", "Paint", "2026-07-06", "2026-07-10")], r#","containers":[{"id":"x","label":"Freighters","picture":"freighter","contains":["a","b"]}]"#)
            .replace(r#""end":"2026-06-26""#, r#""end":"2026-06-26","picture":"loader-droid""#)
            .replace(r#""end":"2026-07-10""#, r#""end":"2026-07-10","picture":"ledger""#);
        let (geometry, warnings) = drawn(&spec);
        assert!(warnings.is_empty(), "{warnings:?}");
        let (a, inside) = (node(&geometry, "a"), item(&geometry, "a"));
        let picture = inside.picture.as_ref().unwrap();
        assert_eq!((inside.place, picture.size), (LabelPlace::Inside, 18.0));
        assert!(a.height >= 24.0 && picture.y >= a.y && picture.y + picture.size <= a.y + a.height);
        assert!(inside.label.x >= picture.x + picture.size);
        let beside = item(&geometry, "b");
        assert_ne!(beside.place, LabelPlace::Inside);
        assert!(beside.label.x >= beside.picture.as_ref().unwrap().x + 18.0);
        let band = &geometry.gantt.as_ref().unwrap().bands[0];
        let group = band.picture.as_ref().unwrap();
        assert!(band.label.as_ref().unwrap().x >= group.x + group.size && band.height >= group.size);
        assert!(check(&chart(&spec), &geometry, &Settings::for_tests().gantt).is_empty(), "{:?}", check(&chart(&spec), &geometry, &Settings::for_tests().gantt));
    }

    #[test]
    fn groups_are_bands_in_their_order_and_an_outer_group_turns_its_label() {
        let spec = spec_with(
            &[("a", "Survey", "2026-01-05", "2026-02-27"), ("b", "Build", "2026-03-02", "2026-05-29"), ("c", "Crew", "2026-02-02", "2026-04-30"), ("d", "Loose", "2026-06-01", "2026-06-30")],
            r#","containers":[{"id":"fleet","label":"The fleet of the outer docks","contains":["ships","crews"]},{"id":"ships","label":"Freighters","contains":["a","b"]},{"id":"crews","label":"Crews","contains":["c"]}]"#,
        );
        let (geometry, _) = drawn(&spec);
        let bands = &geometry.gantt.as_ref().unwrap().bands;
        let ids: Vec<Option<&str>> = bands.iter().map(|band| band.container.as_deref()).collect();
        assert_eq!(ids, [Some("ships"), Some("crews"), None, Some("fleet")]);
        assert!(bands[3].turned);
        assert_eq!((bands[0].tint, bands[1].tint, bands[2].tint), (0, 1, 0));
        assert!(bands[0].y + bands[0].height <= bands[1].y + 0.01);
        assert!(bands[3].height >= bands[0].height + bands[1].height - 0.01);
        assert_eq!(geometry.gantt.as_ref().unwrap().left_columns.len(), 2);
        assert!(check(&chart(&spec), &geometry, &Settings::for_tests().gantt).is_empty(), "{:?}", check(&chart(&spec), &geometry, &Settings::for_tests().gantt));
    }

    #[test]
    fn a_group_description_stands_under_its_label_in_the_widest_column() {
        let spec = spec_with(
            &[("a", "Survey", "2026-01-05", "2026-02-27"), ("b", "Build", "2026-03-02", "2026-05-29")],
            r#","containers":[{"id":"port","label":"Port","description":"An outer group has no room for it","contains":["x"]},{"id":"x","label":"Freighters","description":"The cargo fleet of the port: hulls, drives and shields made ready for the season","contains":["a","b"]}]"#,
        );
        let (geometry, warnings) = drawn(&spec);
        let gantt = geometry.gantt.as_ref().unwrap();
        let band = &gantt.bands[0];
        let (label, description) = (band.label.as_ref().unwrap(), band.description.as_ref().unwrap());
        assert!(band.description_lines.len() >= 2, "{:?}", band.description_lines);
        assert!(description.y >= label.y + label.height);
        assert_eq!(gantt.left_columns.last().unwrap()[1], 180.0);
        assert!(description.width <= 180.0 - 12.0);
        assert!(band.height >= label.height + description.height + 12.0);
        assert!(gantt.bands.iter().find(|band| band.turned).unwrap().description.is_none());
        assert!(warnings.iter().any(|warning| warning.contains("container port") && warning.contains("description of an outer group")), "{warnings:?}");
        assert!(check(&chart(&spec), &geometry, &Settings::for_tests().gantt).is_empty(), "{:?}", check(&chart(&spec), &geometry, &Settings::for_tests().gantt));
    }

    /// A Gantt chart draws no children and no tags: each is named in a warning, the tags are not checked beyond
    /// their shape, and nothing of them reaches the bars or the legend.
    #[test]
    fn children_and_tags_are_left_out_of_a_chart_with_warnings() {
        let mut spec = spec_with(&[("a", "Survey", "2026-01-05", "2026-02-27"), ("b", "Dredge", "2026-03-02", "2026-04-30")], "");
        spec = spec.replacen(
            r#""name":"Survey""#,
            r#""name":"Survey","tags":["night","nowhere"],"children":[{"name":"Sonar"}]"#,
            1,
        );
        spec = spec.replacen(r#""kind":"gantt""#, r#""kind":"gantt","tags":[{"id":"night","description":"no label, no picture","color":"blue"}]"#, 1);
        spec.insert_str(spec.len() - 1, r#","containers":[{"id":"x","label":"Docks","contains":["a","b"],"tags":["night"]}]"#);
        let (geometry, warnings) = drawn(&spec);
        for expected in ["node a: a Gantt chart does not draw children, tags", "container x: a Gantt chart does not draw tags", "a Gantt chart does not draw tags"] {
            assert!(warnings.iter().any(|warning| warning == expected), "{expected}: {warnings:?}");
        }
        assert!(geometry.nodes.iter().all(|node| node.tags.is_none() && node.children.is_none()));
        assert!(geometry.tags.is_empty());
        assert!(geometry.legend.as_ref().is_none_or(|legend| legend.tags.is_empty()));
        // Its legend does not answer the pointer: no hand, no mark, no fade.
        let settings = Settings::for_tests();
        let svg = crate::svg::render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        assert!(!svg.contains("svg[data-kind-focus]") && !svg.contains("svg[data-tag-focus]") && !svg.contains("data-node-tags="));
    }

    #[test]
    fn a_long_group_label_wraps_and_its_band_grows() {
        let spec = spec_with(
            &[("a", "Survey", "2026-01-05", "2026-02-27")],
            r#","containers":[{"id":"x","label":"The long and winding road of the freighters of the outer docks and their crews","contains":["a"]}]"#,
        );
        let (geometry, _) = drawn(&spec);
        let band = &geometry.gantt.as_ref().unwrap().bands[0];
        assert!(band.lines.len() >= 2);
        assert!(band.height > 14.0 + 12.0);
        assert!(band.label.as_ref().unwrap().width <= 180.0);
    }

    #[test]
    fn a_bar_starts_straight_unless_it_follows_a_bar_back_to_back() {
        let spec = spec_with(
            &[("a", "Survey", "2026-01-05", "2026-02-27"), ("b", "Build", "2026-03-02", "2026-05-29"), ("c", "Paint", "2026-05-30", "2026-06-30")],
            "",
        );
        let (geometry, _) = drawn(&spec);
        assert_eq!(node(&geometry, "a").y, node(&geometry, "c").y);
        let notched = |id: &str| matches!(item(&geometry, id).shape, GanttShape::Bar { notch: true, .. });
        assert_eq!((notched("a"), notched("b"), notched("c")), (false, false, true));
        assert!(check(&chart(&spec), &geometry, &Settings::for_tests().gantt).is_empty(), "{:?}", check(&chart(&spec), &geometry, &Settings::for_tests().gantt));
    }

    #[test]
    fn a_chart_taller_than_its_page_has_bars_of_fewer_lines() {
        let works = |count: usize| -> Vec<(String, &str, &str, &str)> {
            (0..count).map(|index| (format!("w{index}"), "Overhaul of the drives", "2026-03-01", "2026-03-31")).collect()
        };
        let spec = |count: usize| {
            let works = works(count);
            spec_with(&works.iter().map(|(id, name, start, end)| (id.as_str(), *name, *start, *end)).collect::<Vec<_>>(), "")
        };
        let (few, _) = drawn(&spec(5));
        assert_eq!(item(&few, "w0").place, LabelPlace::Inside);
        assert_eq!(item(&few, "w0").lines.len(), 2);
        assert_eq!(node(&few, "w0").height, 24.0);
        let (many, warnings) = drawn(&spec(30));
        assert!(many.view_box[1] <= many.view_box[0] / 1.414 + 0.5, "{:?}", many.view_box);
        assert!(many.nodes.iter().all(|node| node.height == 14.0));
        assert_eq!(item(&many, "w0").place, LabelPlace::After);
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn a_milestone_label_stands_out_of_its_row_over_free_space_and_grows_it_else() {
        let name = "Fleet ready for the trade season of the docks";
        let spec = spec_with(&[("m", name, "2026-06-15", "")], "");
        let (geometry, _) = drawn(&spec);
        let label = &item(&geometry, "m").label;
        assert_eq!(item(&geometry, "m").lines.len(), 2);
        assert!(label.height > node(&geometry, "m").height);
        // One row of a diamond, the padding of the band and the room of the triangle of the today line.
        assert_eq!(geometry.gantt.as_ref().unwrap().bands[0].height, 14.0 + 12.0 + 7.0);
        assert!(check(&chart(&spec), &geometry, &Settings::for_tests().gantt).is_empty(), "{:?}", check(&chart(&spec), &geometry, &Settings::for_tests().gantt));
        let spec = spec_with(&[("m", name, "2026-06-15", ""), ("n", name, "2026-06-16", "")], "");
        let (geometry, _) = drawn(&spec);
        let (m, n) = (node(&geometry, "m"), node(&geometry, "n"));
        assert!(n.y - m.y >= label.height + 5.0 - 0.5, "{} {}", m.y, n.y);
        assert!(check(&chart(&spec), &geometry, &Settings::for_tests().gantt).is_empty(), "{:?}", check(&chart(&spec), &geometry, &Settings::for_tests().gantt));
    }

    #[test]
    fn a_milestone_is_a_diamond_on_its_day_with_its_label_after_it() {
        let spec = spec_with(
            &[("a", "Survey", "2026-01-05", "2026-02-27"), ("m", "Fleet ready", "2026-06-15", ""), ("n", "Second", "2026-06-15", "")],
            "",
        );
        let (geometry, _) = drawn(&spec);
        let m = node(&geometry, "m");
        assert_eq!(item(&geometry, "m").shape, GanttShape::Diamond);
        assert_eq!(item(&geometry, "m").place, LabelPlace::After);
        assert_eq!(m.height, 14.0);
        let periods = &geometry.gantt.as_ref().unwrap().periods;
        let day_x = periods[5].x + periods[5].width * 14.5 / 30.0;
        assert!((m.x + m.width / 2.0 - day_x).abs() < 0.5);
        assert_ne!(m.y, node(&geometry, "n").y);
        assert!(check(&chart(&spec), &geometry, &Settings::for_tests().gantt).is_empty(), "{:?}", check(&chart(&spec), &geometry, &Settings::for_tests().gantt));
    }

    #[test]
    fn arrows_go_from_the_end_of_one_node_to_the_start_of_the_next_crossing_nothing() {
        let spec = spec_with(
            &[
                ("a", "Survey", "2026-01-05", "2026-02-27"),
                ("b", "Build", "2026-03-02", "2026-05-29"),
                ("c", "Crew training", "2026-01-12", "2026-04-30"),
                ("d", "Trials", "2026-06-01", "2026-08-31"),
                ("e", "Paint", "2026-03-15", "2026-05-01"),
            ],
            r#","relations":[{"from":"a","to":"b"},{"from":"a","to":"e"},{"from":"c","to":"d"},{"from":"b","to":"d"},{"from":"d","to":"e"}]"#,
        );
        let (geometry, warnings) = drawn(&spec);
        assert_eq!(geometry.edges.len(), 5);
        let a_to_b = &geometry.edges[0];
        assert_eq!(a_to_b.points.len(), 2);
        assert!(warnings.iter().any(|warning| warning.contains("e starts before d ends")));
        for edge in &geometry.edges[..4] {
            let (from, to) = (node(&geometry, &edge.from), node(&geometry, &edge.to));
            let (first, last) = (edge.points[0], edge.points[edge.points.len() - 1]);
            assert!(first[0] >= from.x + from.width - 8.0, "{} leaves {:?}", edge.id, first);
            assert!(last[0] <= to.x + 8.0, "{} enters {:?}", edge.id, last);
        }
        let problems = check(&chart(&spec), &geometry, &Settings::for_tests().gantt);
        assert!(problems.iter().all(|problem| !problem.contains("arrow of r0") && !problem.contains("arrow of r2")), "{problems:?}");
    }

    #[test]
    fn today_is_a_line_inside_the_scale_and_none_outside() {
        let (geometry, _) = drawn(&spec_with(&[("a", "Survey", "2026-01-05", "2026-02-27")], ""));
        let today = geometry.gantt.as_ref().unwrap().today.as_ref().unwrap();
        assert_eq!(today.moment, point_of("2026-04-20").unwrap());
        assert_eq!((today.top, geometry.gantt.as_ref().unwrap().today_mark), (geometry.gantt.as_ref().unwrap().header_y, 7.0));
        let periods = &geometry.gantt.as_ref().unwrap().periods;
        assert!((today.x - (periods[3].x + periods[3].width * 19.5 / 30.0)).abs() < 0.5);
        let outside = spec_with(&[("a", "Survey", "2026-01-05", "2026-02-27")], "").replace("2026-04-20", "2027-05-01");
        let (geometry, warnings) = drawn(&outside);
        assert!(geometry.gantt.as_ref().unwrap().today.is_none());
        assert!(warnings.is_empty(), "{warnings:?}");
        let unfixed = spec_with(&[("a", "Survey", "2026-01-05", "2026-02-27")], "").replace(r#""today":"2026-04-20","#, "");
        let (geometry, _) = build_gantt(&chart(&unfixed), "hash", &Settings::for_tests(), point_of("2026-07-01").unwrap()).unwrap();
        assert_eq!(geometry.gantt.as_ref().unwrap().today.as_ref().unwrap().moment, point_of("2026-07-01").unwrap());
    }

    #[test]
    fn fields_a_gantt_chart_does_not_draw_are_named() {
        let spec = spec_with(&[("a", "Survey", "2026-01-05", "2026-02-27")], "").replace(r#""end":"2026-02-27""#, r#""end":"2026-02-27","icon":"go","technology":"x""#);
        let (_, warnings) = drawn(&spec);
        assert!(warnings.iter().any(|warning| warning.contains("node a") && warning.contains("icon") && warning.contains("technology")));
    }

    #[test]
    fn the_model_has_its_gantt_section() {
        assert_eq!(Settings::for_tests().gantt.width_pixels, 1280.0);
        assert_eq!(Settings::for_tests().gantt.label_lines_max, 3);
    }
}
