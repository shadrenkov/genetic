//! The author's grid: ordered rows and columns, every node in a cell; cells become containers bound by two bindings.
//!
//! The spec names the cell of a node by its `row` and `column`, or of a top-level container and so of all its nodes.
//! After validation `expand` turns every cell that holds something into a cell container: a top-level container
//! whose members are the nodes and top-level containers naming that cell, under an id no node or container of the
//! author has (`cell_container_id`). A cell is an area of one band on each axis. For the search, the slot layout,
//! the router and the score a cell container is a container like any other; its mark `area` gives it to the two
//! bindings of the grid (`bindings`): the rows one under another and the columns side by side, both with the full
//! extent. A row or a column that no area covers has no cell container and is no band of a binding.

use crate::flows::{Binding, BoundMember, Extent};
use crate::slots::Axis;
use crate::graph::GraphContainer;
use crate::spec::{DiagramSpec, GridDrawing, LineStyle, SpecBand, SpecContainer, SpecGrid};
use std::collections::{BTreeMap, BTreeSet};
use crate::hashing::{HashMap, HashSet};

/// A run of bands of one dimension of the grid: the first and the last, indices into its rows or its columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BandSpan {
    pub first: usize,
    pub last: usize,
}

/// An area of the grid: a rectangle of rows and columns; a cell is an area of one band on each axis. None — the grid
/// has no bands of that dimension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridArea {
    pub row: Option<BandSpan>,
    pub column: Option<BandSpan>,
}

/// How the grid is drawn: its cells as frames — lanes or phases —, or as a table with title cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drawing {
    Frames,
    Table,
}

/// Frames only in `auto`, for a grid of one dimension without a map whose bands have no description and no picture.
pub fn drawing(grid: &SpecGrid) -> Drawing {
    let one_dimension = grid.rows.is_empty() || grid.columns.is_empty();
    let plain = grid.rows.iter().chain(&grid.columns).all(|band| band.description.is_none() && band.picture.is_none());
    match grid.drawing {
        GridDrawing::Auto if one_dimension && plain && grid.area_map.is_empty() => Drawing::Frames,
        _ => Drawing::Table,
    }
}

/// The dimensions of the grid in the order the messages name them: the rows, then the columns.
const DIMENSIONS: [Axis; 2] = [Axis::Down, Axis::Right];

/// A dimension of the grid is the axis its bands follow one another along: rows along `Down`, columns along `Right`.
impl Axis {
    fn plural(self) -> &'static str {
        self.pick("columns", "rows")
    }

    fn bands(self, grid: &SpecGrid) -> &[SpecBand] {
        self.pick(&grid.columns, &grid.rows)
    }

    fn of(self, area: &GridArea) -> Option<BandSpan> {
        self.pick(area.column, area.row)
    }

    fn set(self, area: &mut GridArea, value: Option<BandSpan>) {
        *self.pick(&mut area.column, &mut area.row) = value;
    }
}

/// The marks of a map: a bracket opens and closes a name that may hold spaces; a point is a cell in no area.
const OPEN: char = '[';
const CLOSE: char = ']';
const NO_AREA: &str = ".";

/// The areas of the map of a grid, in the order their first cell is met reading the rows from the top, and the area
/// of every cell. Empty without a map.
#[derive(Default)]
struct Map {
    areas: Vec<(String, GridArea)>,
    /// By row and column: the place of the cell's area among `areas`; None — a cell in no area.
    cells: Vec<Vec<Option<usize>>>,
}

impl Map {
    fn find(&self, name: &str) -> Option<GridArea> {
        self.areas.iter().find(|(id, _)| id == name).map(|&(_, area)| area)
    }

    /// The id of the area that is exactly `cell`; a cell holding nodes by its bands lies in no area.
    fn name_of(&self, cell: &GridArea) -> Option<&str> {
        self.areas.iter().find(|(_, area)| area == cell).map(|(id, _)| id.as_str())
    }

    /// The area a cell lies in; none for a cell in no area and for a grid without a map.
    fn at(&self, row: usize, column: usize) -> Option<&str> {
        self.cells.get(row)?[column].map(|place| self.areas[place].0.as_str())
    }
}

/// The item of `areas` that describes an area of the map, or a bare one of its id.
pub fn area_item(grid: &SpecGrid, id: &str) -> SpecBand {
    grid.areas.iter().find(|item| item.id == id).cloned().unwrap_or_else(|| SpecBand { id: id.to_string(), ..Default::default() })
}

/// The areas of the map of a valid grid with their ids, in the order their first cell is met reading the rows from
/// the top; none without a map.
pub fn map_areas(grid: &SpecGrid) -> Vec<(String, GridArea)> {
    read_map(grid).expect("the map of a valid spec").areas
}

/// The words of a line of the map, a point for a cell in no area: split by runs of spaces; a name in brackets is
/// one word and may hold spaces.
fn words(line: &str, number: usize) -> Result<Vec<String>, String> {
    let mut words: Vec<String> = Vec::new();
    let mut rest = line.trim_start_matches(' ');
    while !rest.is_empty() {
        let fail = |what: String| format!("grid: area_map line {number}: {what} at word {}", words.len() + 1);
        let word = if let Some(inner) = rest.strip_prefix(OPEN) {
            let Some(end) = inner.find(CLOSE) else { return Err(fail(format!("an unclosed {OPEN}"))) };
            let name = inner[..end].trim();
            if name.contains(OPEN) {
                return Err(fail(format!("a {OPEN} inside a name")));
            }
            if name.is_empty() {
                return Err(fail(format!("an empty {OPEN}{CLOSE}")));
            }
            if name == NO_AREA {
                return Err(fail(format!("{OPEN}{NO_AREA}{CLOSE} — write {NO_AREA} bare")));
            }
            rest = &inner[end + 1..];
            if !rest.is_empty() && !rest.starts_with(' ') {
                return Err(fail(format!("no space after {CLOSE}")));
            }
            name
        } else {
            let end = rest.find(' ').unwrap_or(rest.len());
            let word = &rest[..end];
            if let Some(mark) = word.chars().find(|&mark| mark == OPEN || mark == CLOSE) {
                return Err(fail(format!("a {mark} inside a word")));
            }
            rest = &rest[end..];
            word
        };
        words.push(word.to_string());
        rest = rest.trim_start_matches(' ');
    }
    Ok(words)
}

/// A count and its word, plural unless one.
fn counted(count: usize, word: &str) -> String {
    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
}

/// The rows and columns a run of bands covers, 1-based, as the messages say it.
fn range(name: &str, span: BandSpan) -> String {
    match span.first == span.last {
        true => format!("{name} {}", span.first + 1),
        false => format!("{name}s {}–{}", span.first + 1, span.last + 1),
    }
}

/// The map of a grid, checked: the tokens, the sizes against the bands, one rectangle per area, the descriptions of
/// the areas. Empty without a map.
fn read_map(grid: &SpecGrid) -> Result<Map, String> {
    if grid.area_map.is_empty() {
        return match grid.areas.is_empty() {
            true => Ok(Map::default()),
            false => Err("grid: areas need an area_map".into()),
        };
    }
    let lines: Vec<Vec<String>> =
        grid.area_map.iter().enumerate().map(|(place, line)| words(line, place + 1)).collect::<Result<_, _>>()?;
    if !grid.rows.is_empty() && lines.len() != grid.rows.len() {
        return Err(format!("grid: area_map has {}, the rows are {}", counted(lines.len(), "line"), grid.rows.len()));
    }
    for (place, line) in lines.iter().enumerate() {
        let number = place + 1;
        if line.is_empty() {
            return Err(format!("grid: area_map line {number} has no words"));
        }
        let (count, against) = match grid.columns.is_empty() {
            true => (lines[0].len(), "line 1 has"),
            false => (grid.columns.len(), "the columns are"),
        };
        if line.len() != count {
            return Err(format!("grid: area_map line {number} has {}, {against} {count}", counted(line.len(), "word")));
        }
    }
    // One rectangle per id: its bounding box holds no other word.
    let mut map = Map { areas: Vec::new(), cells: lines.iter().map(|line| vec![None; line.len()]).collect() };
    let mut boxes: Vec<(&str, [usize; 4])> = Vec::new();
    for (row, line) in lines.iter().enumerate() {
        for (column, word) in line.iter().enumerate().filter(|(_, word)| *word != NO_AREA) {
            match boxes.iter_mut().find(|(id, _)| id == word) {
                Some((_, bounds)) => *bounds = [bounds[0], bounds[1].max(row), bounds[2].min(column), bounds[3].max(column)],
                None => boxes.push((word, [row, row, column, column])),
            }
        }
    }
    for (place, &(id, [top, bottom, left, right])) in boxes.iter().enumerate() {
        let (rows, columns) = (BandSpan { first: top, last: bottom }, BandSpan { first: left, last: right });
        for row in top..=bottom {
            for column in left..=right {
                if lines[row][column] != id {
                    return Err(format!(
                        "grid: area {id} is not a rectangle: {}, {} hold other cells",
                        range("row", rows),
                        range("column", columns)
                    ));
                }
                map.cells[row][column] = Some(place);
            }
        }
        map.areas.push((id.to_string(), GridArea { row: Some(rows), column: Some(columns) }));
    }
    for (place, item) in grid.areas.iter().enumerate() {
        let id = &item.id;
        if id == NO_AREA {
            return Err(format!("grid: area \"{NO_AREA}\" — the id {NO_AREA} marks a cell in no area"));
        }
        if id.trim() != id {
            return Err(format!("grid: area \"{id}\" — an id has no leading or trailing space"));
        }
        if grid.areas[..place].iter().any(|before| before.id == *id) {
            return Err(format!("grid: area {id} is listed twice"));
        }
        if map.find(id).is_none() {
            return Err(format!("grid: area {id} is described but area_map does not name it"));
        }
        crate::spec::check_hint(item.hint.as_deref(), &format!("grid: area {id}"))?;
    }
    for (id, _) in &map.areas {
        for dimension in DIMENSIONS {
            if dimension.bands(grid).iter().any(|band| band.id == *id) {
                return Err(format!("grid: area {id} shares its id with a {}", dimension.name()));
            }
        }
    }
    Ok(map)
}

/// The band a node or a container names in a dimension.
fn named(dimension: Axis, row: &Option<String>, column: &Option<String>) -> Option<String> {
    dimension.pick(column, row).clone()
}

/// The rules of the grid, after the references of the spec are checked: the bands, the map, the places the nodes
/// and the top-level containers name, the strict flows within one area. A spec without a grid names no place.
pub fn validate(spec: &DiagramSpec) -> Result<(), String> {
    cells(spec).map(|_| ())
}

/// What a node or a top-level container names: its span in each dimension, and its area when it names one.
struct Named {
    spans: GridArea,
    area: Option<String>,
}

/// A place as the messages say it: its area, or its band in each of `dimensions`.
fn place_text(area: Option<&str>, cell: &GridArea, dimensions: &[Axis], grid: &SpecGrid) -> String {
    match area {
        Some(area) => format!("area {area}"),
        None => dimensions
            .iter()
            .map(|&dimension| format!("{} {}", dimension.name(), dimension.bands(grid)[dimension.of(cell).expect("a band").first].id))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// The cell of every node of a valid spec with a grid, by spec order of the nodes; an error otherwise. Empty for a
/// spec without a grid.
fn cells(spec: &DiagramSpec) -> Result<Vec<GridArea>, String> {
    let Some(grid) = &spec.grid else {
        return match named_cells(spec).into_iter().next() {
            Some((word, owner, value)) => Err(format!("{owner}: {word} {value} — the spec has no grid")),
            None => Ok(Vec::new()),
        };
    };
    let map = read_map(grid)?;
    let index = band_index(grid)?;
    let mapped = !grid.area_map.is_empty();
    let parent_of = spec.parent_container_of();
    let containers: HashMap<&str, &SpecContainer> =
        spec.containers.iter().map(|container| (container.id.as_str(), container)).collect();
    // The band a member names in a dimension, checked against the grid.
    let band = |dimension: Axis, owner: &str, value: Option<String>| -> Result<Option<usize>, String> {
        let Some(value) = value else { return Ok(None) };
        match index[dimension as usize].get(value.as_str()) {
            Some(&band) => Ok(Some(band)),
            None if mapped && dimension.bands(grid).is_empty() => Err(format!(
                "{owner}: {} {value} — the grid has no {}; name an area",
                dimension.name(),
                dimension.plural()
            )),
            None => Err(format!("{owner}: unknown {} {value}", dimension.name())),
        }
    };
    // The place an owner names: an area, or a row and a column, never both.
    let place = |owner: &str, area: &Option<String>, row: &Option<String>, column: &Option<String>| -> Result<Named, String> {
        let mut named_place = Named { spans: GridArea { row: None, column: None }, area: area.clone() };
        if let Some(name) = area {
            let Some(found) = map.find(name) else { return Err(format!("{owner}: unknown area {name}")) };
            if let Some((dimension, value)) = DIMENSIONS.into_iter().find_map(|dimension| named(dimension, row, column).map(|value| (dimension, value))) {
                return Err(format!("{owner}: area {name} and {} {value} — name one place", dimension.name()));
            }
            named_place.spans = found;
            return Ok(named_place);
        }
        for dimension in DIMENSIONS {
            let span = band(dimension, owner, named(dimension, row, column))?.map(|band| BandSpan { first: band, last: band });
            dimension.set(&mut named_place.spans, span);
        }
        Ok(named_place)
    };
    // A cell named by its bands lies in no area of the map.
    let outside = |owner: &str, spans: &GridArea| -> Result<(), String> {
        if let (Some(row), Some(column)) = (spans.row, spans.column)
            && let Some(area) = map.at(row.first, column.first)
        {
            return Err(format!(
                "{owner}: row {}, column {} lies in area {area} — write \"area\": \"{area}\"",
                grid.rows[row.first].id, grid.columns[column.first].id
            ));
        }
        Ok(())
    };
    let mut container_places: HashMap<&str, Named> = HashMap::default();
    for container in &spec.containers {
        let owner = format!("container {}", container.id);
        let named_place = place(&owner, &container.area_name, &container.row, &container.column)?;
        if named_place.area.is_none() {
            outside(&owner, &named_place.spans)?;
        }
        let names = named_place.area.is_some() || container.row.is_some() || container.column.is_some();
        if names && parent_of.contains_key(&container.id) {
            return Err(format!("{owner}: only a top-level container names a cell"));
        }
        container_places.insert(container.id.as_str(), named_place);
    }
    // The top-level container around a node: the steps up are bounded, a cycle of containers is named elsewhere.
    let top_of = |id: &str| -> Option<&SpecContainer> {
        let mut top = None;
        let mut current = parent_of.get(id);
        for _ in 0..=spec.containers.len() {
            let Some(parent) = current else { break };
            top = containers.get(parent.as_str()).copied();
            current = parent_of.get(parent);
        }
        top
    };
    let mut cells = Vec::with_capacity(spec.nodes.len());
    for node in &spec.nodes {
        let owner = format!("node {}", node.id);
        let top = top_of(&node.id);
        let own = place(&owner, &node.area_name, &node.row, &node.column)?;
        let outer = top.map(|top| &container_places[top.id.as_str()]);
        let mut cell = GridArea { row: None, column: None };
        for dimension in DIMENSIONS {
            let (own_span, outer_span) = (dimension.of(&own.spans), outer.and_then(|outer| dimension.of(&outer.spans)));
            if let (Some(own_span), Some(outer_span), Some(top), Some(outer)) = (own_span, outer_span, top, outer)
                && own_span != outer_span
            {
                return Err(format!(
                    "{owner}: {}, but its container {} lies in {}",
                    place_text(own.area.as_deref(), &own.spans, &[dimension], grid),
                    top.id,
                    place_text(outer.area.as_deref(), &outer.spans, &[dimension], grid)
                ));
            }
            let value = outer_span.or(own_span);
            if value.is_none() {
                if !dimension.bands(grid).is_empty() {
                    return Err(format!(
                        "{owner}: no {0} — every node of a grid with {1} names its {0}",
                        dimension.name(),
                        dimension.plural()
                    ));
                }
                if mapped {
                    return Err(format!("{owner}: no area — every node of a grid without {} names its area", dimension.plural()));
                }
            }
            dimension.set(&mut cell, value);
        }
        if own.area.is_none() && outer.is_none_or(|outer| outer.area.is_none()) {
            outside(&owner, &cell)?;
        }
        cells.push(cell);
    }
    let place: HashMap<&str, usize> = spec.nodes.iter().enumerate().map(|(place, node)| (node.id.as_str(), place)).collect();
    // The place of a cell as the messages say it: its area, or its row and its column.
    let spot = |cell: &GridArea| place_text(map.name_of(cell), cell, &DIMENSIONS, grid);
    // A top-level container lies in one cell: all its nodes agree.
    for container in spec.containers.iter().filter(|container| !parent_of.contains_key(&container.id)) {
        let nodes = crate::spec::container_places(spec, &container.id, spec.containers.len());
        if let Some(&first) = nodes.first()
            && let Some(&other) = nodes.iter().find(|&&other| cells[other] != cells[first])
        {
            let (a, b) = (map.name_of(&cells[first]), map.name_of(&cells[other]));
            if a.is_some() || b.is_some() {
                let told = match (a, b) {
                    (Some(a), Some(b)) => format!("areas {a} and {b}"),
                    _ => format!("{} and {}", spot(&cells[first]), spot(&cells[other])),
                };
                return Err(format!("container {}: its nodes lie in {told}", container.id));
            }
            // Rows are told first, then columns.
            let dimension = DIMENSIONS.into_iter().find(|&dimension| dimension.of(&cells[first]) != dimension.of(&cells[other])).expect("cells differ");
            let bands = dimension.bands(grid);
            let (a, b) = (dimension.of(&cells[first]).expect("a band"), dimension.of(&cells[other]).expect("a band"));
            return Err(format!(
                "container {}: its nodes lie in {} {} and {}",
                container.id,
                dimension.plural(),
                bands[a.first].id,
                bands[b.first].id
            ));
        }
    }
    // A strict flow keeps its items in one slot line: in one cell, or in one area of a map.
    for flow in &spec.flows {
        if !crate::flows::FlowKind::parse(&flow.kind).is_some_and(|kind| kind.is_strict()) {
            continue;
        }
        let items: Vec<(&String, usize)> =
            flow.items.iter().filter_map(|item| place.get(item.as_str()).map(|&place| (item, place))).collect();
        if let Some(&(first, first_place)) = items.first()
            && let Some(&(other, other_place)) = items.iter().find(|&&(_, place)| cells[place] != cells[first_place])
        {
            let areas = [first_place, other_place].iter().all(|&place| map.name_of(&cells[place]).is_some());
            let unit = if areas { "area" } else { "cell" };
            return Err(format!(
                "flow {}: a {} flow keeps its items in one {unit}; {first} and {other} lie in different {unit}s",
                flow.id, flow.kind
            ));
        }
    }
    // A soft flow follows the grid: an order no placement in the grid keeps is an error, not a flow repair gives up.
    let cell_of = |item: &str| -> Option<GridArea> {
        match place.get(item) {
            Some(&node) => Some(cells[node]),
            None => crate::spec::container_places(spec, item, spec.containers.len()).first().map(|&node| cells[node]),
        }
    };
    for flow in &spec.flows {
        let Some(kind) = crate::flows::FlowKind::parse(&flow.kind).filter(|kind| !kind.is_strict()) else { continue };
        let items: Vec<(&String, GridArea)> =
            crate::flows::ordered_items(flow).into_iter().filter_map(|item| cell_of(item).map(|cell| (item, cell))).collect();
        for pair in items.windows(2) {
            let ((first, first_cell), (next, next_cell)) = (pair[0], pair[1]);
            // The next item stands up a row or left a column of the earlier one: wholly before it on the axis.
            let back = |dimension: Axis| matches!((dimension.of(&first_cell), dimension.of(&next_cell)), (Some(a), Some(b)) if b.last < a.first);
            let (up, left) = (back(Axis::Down), back(Axis::Right));
            let contradicted = match kind {
                crate::flows::FlowKind::TopToBottom => up,
                crate::flows::FlowKind::LeftToRight => left,
                // To the right or below, never up or left: either breaks both.
                crate::flows::FlowKind::LeftToRightTopToBottom => up || left,
                // Any of the kinds above: only a step both up and left breaks every one.
                _ => up && left,
            };
            if !contradicted {
                continue;
            }
            // The message names the order the kind reads: rows down, columns to the right, rows first for the others.
            let rows = match kind {
                crate::flows::FlowKind::LeftToRight => false,
                crate::flows::FlowKind::TopToBottom => true,
                _ => up,
            };
            let dimension = if rows { Axis::Down } else { Axis::Right };
            let side = if rows { "below" } else { "right of" };
            let name = |cell: &GridArea| place_text(map.name_of(cell), cell, &[dimension], grid);
            return Err(format!(
                "flow {}: {first} lies in {}, {side} {next} in {} — the grid fixes the order of its {}",
                flow.id,
                name(&first_cell),
                name(&next_cell),
                dimension.plural()
            ));
        }
    }
    Ok(cells)
}

/// Every area, row and column a node or a container of the spec names: the word of the place, the owner as messages
/// name it, and the band or the area.
fn named_cells(spec: &DiagramSpec) -> Vec<(&'static str, String, String)> {
    let nodes = spec.nodes.iter().map(|node| (format!("node {}", node.id), &node.row, &node.column, &node.area_name));
    let containers = spec
        .containers
        .iter()
        .map(|container| (format!("container {}", container.id), &container.row, &container.column, &container.area_name));
    nodes
        .chain(containers)
        .flat_map(|(owner, row, column, area)| {
            let bands = DIMENSIONS.into_iter().filter_map(move |dimension| named(dimension, row, column).map(|value| (dimension.name(), value)));
            bands.chain(area.clone().map(|value| ("area", value))).map(move |(word, value)| (word, owner.clone(), value))
        })
        .collect()
}

/// A kind drawn at once has no grid: a `grid`, or a node or a container naming a row, a column or an area, is an
/// error naming it, with the reason of the kind; a node names only the first part of the reason, before a `;`.
pub fn refuse(spec: &DiagramSpec, reason: &str) -> Result<(), String> {
    if spec.grid.is_some() {
        return Err(format!("grid: {reason}"));
    }
    match named_cells(spec).into_iter().next() {
        Some((word, owner, _)) => Err(format!("{owner}: {word} — {}", reason.split(';').next().unwrap_or(reason))),
        None => Ok(()),
    }
}

/// Band id → band index, rows first and columns second; ids unique among the rows and the columns. The bands are a
/// namespace of their own: `row` and `column` name them, `contains` and flows never do, so a band may share its id
/// with a node or a container. A grid with a map may have no rows or no columns.
fn band_index(grid: &SpecGrid) -> Result<[HashMap<&str, usize>; 2], String> {
    if grid.rows.is_empty() && grid.columns.is_empty() && grid.area_map.is_empty() {
        return Err("grid: it lists no rows and no columns".into());
    }
    let mut index: [HashMap<&str, usize>; 2] = [HashMap::default(), HashMap::default()];
    for dimension in DIMENSIONS {
        for (place, band) in dimension.bands(grid).iter().enumerate() {
            let name = dimension.name();
            if index[dimension as usize].insert(band.id.as_str(), place).is_some() {
                return Err(format!("grid: {name} {} is listed twice", band.id));
            }
            if dimension == Axis::Right && index[Axis::Down as usize].contains_key(band.id.as_str()) {
                return Err(format!("grid: column {} shares its id with a row", band.id));
            }
            crate::spec::check_hint(band.hint.as_deref(), &format!("grid: {name} {}", band.id))?;
        }
    }
    Ok(index)
}

/// The id of a cell container, unique among the nodes, the containers and the cells before it in `taken`, which
/// it joins. The id of its area; of its band, or `<row>/<column>` in a table — the id a frame of the picture
/// carries —; when a node, a container or an earlier cell has it already, the same behind the word of the cell's
/// kind, `area:`, `row:`, `column:` or `cell:`, and a number after it while that is taken too. So a `contains` naming a node or a
/// container never names a cell, whatever the ids of the bands.
fn cell_container_id(cell: GridArea, area: Option<&str>, grid: &SpecGrid, taken: &mut HashSet<String>) -> String {
    let row = cell.row.and_then(|row| grid.rows.get(row.first)).map(|band| band.id.as_str());
    let column = cell.column.and_then(|column| grid.columns.get(column.first)).map(|band| band.id.as_str());
    let (kind, id) = match (area, row, column) {
        (Some(area), ..) => ("area", area.to_string()),
        (None, Some(row), Some(column)) => ("cell", format!("{row}/{column}")),
        (None, Some(band), None) => (Axis::Down.name(), band.to_string()),
        (None, None, Some(band)) => (Axis::Right.name(), band.to_string()),
        (None, None, None) => unreachable!("a cell of bands names a band"),
    };
    let marked = format!("{kind}:{id}");
    let id = std::iter::once(id)
        .chain(std::iter::once(marked.clone()))
        .chain((2..).map(|number| format!("{marked}:{number}")))
        .find(|candidate| !taken.contains(candidate))
        .expect("an id no one takes");
    taken.insert(id.clone());
    id
}

/// The warnings of the grid of an expanded spec: a grid of one row and one column adds nothing; a row or a column
/// that holds no node; an area that holds no node; a cell in no area of a grid without rows or without columns; an
/// area over the whole grid.
pub fn warnings(spec: &DiagramSpec) -> Vec<String> {
    let Some(grid) = &spec.grid else {
        return Vec::new();
    };
    let mut warnings = Vec::new();
    if grid.rows.len() == 1 && grid.columns.len() == 1 {
        warnings.push("grid: one row and one column add nothing; a container does the same".to_string());
    }
    let areas: Vec<GridArea> = spec.containers.iter().filter_map(|container| container.area).collect();
    for dimension in DIMENSIONS {
        for (place, band) in dimension.bands(grid).iter().enumerate() {
            if !areas.iter().any(|area| covers(dimension, area, place)) {
                warnings.push(format!("grid: {} {} holds no node", dimension.name(), band.id));
            }
        }
    }
    let map = read_map(grid).expect("the map of a valid spec");
    for (id, area) in &map.areas {
        if !areas.contains(area) {
            warnings.push(format!("grid: area {id} holds no node"));
        }
    }
    let missing = match (grid.rows.is_empty(), grid.columns.is_empty()) {
        (true, true) => "rows or columns",
        (true, false) => "rows",
        (false, true) => "columns",
        (false, false) => "",
    };
    for (row, line) in map.cells.iter().enumerate() {
        for column in (0..line.len()).filter(|&column| !missing.is_empty() && line[column].is_none()) {
            warnings.push(format!(
                "grid: area_map line {}, word {}: a cell in no area of a grid without {missing} stays empty",
                row + 1,
                column + 1
            ));
        }
    }
    let whole = |span: Option<BandSpan>, count: usize| span.is_some_and(|span| span.first == 0 && span.last + 1 == count);
    for (id, area) in &map.areas {
        if whole(area.row, map.cells.len()) && whole(area.column, map.cells[0].len()) {
            warnings.push(format!("grid: area {id} covers the whole grid; a container does the same"));
        }
    }
    warnings
}

/// Appends a cell container for every cell that holds something, in the order of the rows and then the columns,
/// and makes the nodes outside containers and the top-level containers that lie in it its members. The spec must be
/// valid; a spec without a grid stays as it is. The text of the spec is not touched: the picture carries it as
/// written.
pub fn expand(spec: &mut DiagramSpec) {
    let Some(grid) = spec.grid.clone() else {
        return;
    };
    let cells = cells(spec).expect("the grid of a valid spec");
    let map = read_map(&grid).expect("the map of a valid spec");
    let parent_of = spec.parent_container_of();
    // By the first band of the area in each dimension, rows first: the order of the containers.
    let mut members: BTreeMap<[Option<usize>; 2], (GridArea, Vec<String>)> = BTreeMap::new();
    let mut member = |cell: GridArea, id: &String| {
        let first = DIMENSIONS.map(|dimension| dimension.of(&cell).map(|span| span.first));
        members.entry(first).or_insert_with(|| (cell, Vec::new())).1.push(id.clone());
    };
    for (node, cell) in spec.nodes.iter().zip(&cells) {
        if !parent_of.contains_key(&node.id) {
            member(*cell, &node.id);
        }
    }
    for container in spec.containers.iter().filter(|container| !parent_of.contains_key(&container.id)) {
        // A container lies in the cell of its nodes; one with no node stays out of the grid.
        let nodes = crate::spec::container_places(spec, &container.id, spec.containers.len());
        if let Some(&first) = nodes.first() {
            member(cells[first], &container.id);
        }
    }
    let frames = drawing(&grid) == Drawing::Frames;
    let mut taken: HashSet<String> =
        spec.nodes.iter().map(|node| node.id.clone()).chain(spec.containers.iter().map(|container| container.id.clone())).collect();
    for (cell, contains) in members.into_values() {
        let row = cell.row.and_then(|row| grid.rows.get(row.first));
        let column = cell.column.and_then(|column| grid.columns.get(column.first));
        let name = map.name_of(&cell);
        let id = cell_container_id(cell, name, &grid, &mut taken);
        // In a drawing of frames the cell is its band; a cell of a table has no title of its own; an area has the
        // title of its item of `areas`, or its id.
        let item = name.map(|name| area_item(&grid, name));
        let band = match name {
            Some(_) => item.as_ref(),
            None if frames => row.or(column),
            None => None,
        };
        spec.containers.push(SpecContainer {
            id,
            lineage: band.map(|band| band.lineage.clone()).unwrap_or_default(),
            label: match (band, name) {
                (Some(band), Some(name)) => Some(band.label.clone().unwrap_or_else(|| name.to_string())),
                (Some(band), None) => band.label.clone(),
                (None, _) => Some(String::new()),
            },
            description: None,
            picture: None,
            contains,
            href: band.and_then(|band| band.href.clone()),
            hint: band.and_then(|band| band.hint.clone()),
            container_type: band.and_then(|band| band.band_type.clone()),
            line: Some(match band {
                Some(band) if name.is_none() => band.line.unwrap_or(LineStyle::Solid),
                Some(band) => band.line.unwrap_or(grid.border),
                None => grid.border,
            }),
            own_shape: None,
            own_padding: None,
            shape: None,
            tags: None,
            row: None,
            column: None,
            area_name: None,
            area: Some(cell),
        });
    }
}

/// Whether the area covers the band `place` of the dimension.
fn covers(dimension: Axis, area: &GridArea, place: usize) -> bool {
    dimension.of(area).is_some_and(|span| (span.first..=span.last).contains(&place))
}

/// A row or a column that holds no node. It has no cell container and takes no slot line; it lives in the drawing
/// alone, a thin frame of its title in the corridor between its neighbours: before the band `before` of the binding
/// along `axis`, or after the last band when `before` is their count.
#[derive(Debug, Clone, PartialEq)]
pub struct EmptyBand {
    pub axis: Axis,
    /// Its place among the rows or the columns of the grid.
    pub band: usize,
    /// The band of the binding it stands before; the count of bands — after the last one.
    pub before: usize,
    /// The title, as a frame title: the label, or the id without one.
    pub label: String,
    /// The band has a type: its title starts with the type icon.
    pub typed: bool,
}

/// The empty rows and columns of an expanded spec, rows first, each in spec order. Empty without a grid.
pub fn empty_bands(spec: &DiagramSpec) -> Vec<EmptyBand> {
    let Some(grid) = &spec.grid else {
        return Vec::new();
    };
    let areas: Vec<GridArea> = spec.containers.iter().filter_map(|container| container.area).collect();
    let mut empty = Vec::new();
    for axis in DIMENSIONS {
        let mut held = 0;
        for (place, band) in axis.bands(grid).iter().enumerate() {
            if areas.iter().any(|area| covers(axis, area, place)) {
                held += 1;
                continue;
            }
            empty.push(EmptyBand {
                axis,
                band: place,
                before: held,
                label: band.label.clone().unwrap_or_else(|| band.id.clone()),
                typed: band.band_type.is_some(),
            });
        }
    }
    empty
}

/// The two bindings of the grid over its area containers: the rows down, a band per row an area covers, and the
/// columns to the right, a band per such column; both with the full extent. Every area is a member over the bands of
/// its span. A grid of rows alone has one column band holding every area, and a grid of columns alone one row band.
/// None without a grid.
pub fn bindings(containers: &[GraphContainer]) -> Vec<Binding> {
    let areas: Vec<(usize, GridArea)> =
        containers.iter().enumerate().filter_map(|(index, container)| container.area.map(|area| (index, area))).collect();
    if areas.is_empty() {
        return Vec::new();
    }
    let binding = |dimension: Axis| -> Binding {
        let mut held: BTreeSet<Option<usize>> = BTreeSet::new();
        for (_, area) in &areas {
            match dimension.of(area) {
                Some(span) => held.extend((span.first..=span.last).map(Some)),
                None => {
                    held.insert(None);
                }
            }
        }
        // The place of a band among the held ones.
        let place = |band: Option<usize>| held.range(..band).count();
        let members = areas
            .iter()
            .map(|&(container, area)| {
                let span = dimension.of(&area);
                BoundMember { container, first: place(span.map(|span| span.first)), last: place(span.map(|span| span.last)) }
            })
            .collect();
        Binding { axis: dimension, count: held.len(), members, extent: Extent::Full }
    };
    vec![binding(Axis::Down), binding(Axis::Right)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::tests::spec_from_json;

    /// The cell containers of an expanded spec: id, label and members.
    fn cell_containers(spec: &DiagramSpec) -> Vec<(String, String, Vec<String>)> {
        spec.containers
            .iter()
            .filter(|container| container.area.is_some())
            .map(|container| (container.id.clone(), container.label.clone().unwrap_or_default(), container.contains.clone()))
            .collect()
    }

    fn owned(cells: &[(&str, &str, &[&str])]) -> Vec<(String, String, Vec<String>)> {
        cells
            .iter()
            .map(|(id, label, members)| (id.to_string(), label.to_string(), members.iter().map(|member| member.to_string()).collect()))
            .collect()
    }

    /// Lanes: a cell container per row, with the label, type and line of its row, in the order of the rows.
    #[test]
    fn lanes_expand_into_one_container_per_row() {
        let spec = spec_from_json(
            r#"{"grid":{"rows":[{"id":"crew","label":"Crew"},{"id":"port","label":"Port","type":"external","line":"dashed"}]},
                "nodes":[{"id":"berth","name":"Berth","row":"port"},{"id":"pilot","name":"Pilot","row":"crew"},
                         {"id":"deck","name":"Deck","row":"crew"}]}"#,
        );
        assert_eq!(cell_containers(&spec), owned(&[("crew", "Crew", &["pilot", "deck"]), ("port", "Port", &["berth"])]));
        let port = spec.containers.iter().find(|container| container.id == "port").unwrap();
        assert_eq!((port.container_type.as_deref(), port.line), (Some("external"), Some(LineStyle::Dashed)));
        assert_eq!(port.area, Some(GridArea { row: Some(BandSpan { first: 1, last: 1 }), column: None }));
        let crew = spec.containers.iter().find(|container| container.id == "crew").unwrap();
        assert_eq!(crew.line, Some(LineStyle::Solid));
    }

    /// Phases: a cell container per column.
    #[test]
    fn phases_expand_into_one_container_per_column() {
        let spec = spec_from_json(
            r#"{"grid":{"columns":[{"id":"load","label":"1. Load"},{"id":"fly","label":"2. Fly"}]},
                "nodes":[{"id":"crate","name":"Crate","column":"load"},{"id":"wing","name":"Wing","column":"fly"}]}"#,
        );
        assert_eq!(cell_containers(&spec), owned(&[("load", "1. Load", &["crate"]), ("fly", "2. Fly", &["wing"])]));
    }

    /// A table: `<row>/<column>` ids, no labels, the border line; an empty cell and an empty row have no container.
    #[test]
    fn a_table_expands_into_cells_without_titles() {
        let spec = spec_from_json(
            r#"{"grid":{"rows":[{"id":"crew"},{"id":"idle"},{"id":"port"}],"columns":[{"id":"load"},{"id":"fly"}],
                        "border":"dotted"},
                "nodes":[{"id":"a","name":"A","row":"crew","column":"load"},{"id":"b","name":"B","row":"crew","column":"fly"},
                         {"id":"c","name":"C","row":"port","column":"fly"}]}"#,
        );
        assert_eq!(cell_containers(&spec), owned(&[("crew/load", "", &["a"]), ("crew/fly", "", &["b"]), ("port/fly", "", &["c"])]));
        assert!(spec.containers.iter().all(|container| container.line == Some(LineStyle::Dotted)));
        assert_eq!(crate::spec::field_warnings(&spec), ["grid: row idle holds no node"]);
    }

    /// An author's container naming a cell becomes a member of that cell's container, with all its nodes; a nested
    /// node may repeat the cell.
    #[test]
    fn a_container_naming_a_cell_lies_in_it() {
        let spec = spec_from_json(
            r#"{"grid":{"rows":[{"id":"crew"},{"id":"port"}]},
                "nodes":[{"id":"pilot","name":"Pilot","row":"crew"},{"id":"berth","name":"Berth","row":"port"},
                         {"id":"crane","name":"Crane"}],
                "containers":[{"id":"dock","label":"Dock","row":"port","contains":["berth","crane"]}]}"#,
        );
        assert_eq!(cell_containers(&spec), owned(&[("crew", "", &["pilot"]), ("port", "", &["dock"])]));
        let graph = crate::graph::DiagramGraph::from_spec(&spec).unwrap();
        let index = |id: &str| graph.containers.iter().position(|container| container.id == id).unwrap();
        assert_eq!(graph.containers[index("dock")].parent, Some(index("port")));
        assert_eq!(graph.containers[index("port")].all_nodes.len(), 2);
    }

    /// A band shares its id with a node and with a container: the cell containers take ids of their own, the node
    /// and the container stay in their cells, and the first placement is valid.
    #[test]
    fn a_band_may_share_its_id_with_a_node_or_a_container() {
        let spec = spec_from_json(
            r#"{"grid":{"columns":[{"id":"net"},{"id":"store"},{"id":"far"}]},
                "nodes":[{"id":"gate","name":"Gate","column":"net"},{"id":"vault","name":"Vault","column":"store"},
                         {"id":"store","name":"Store","column":"far"},{"id":"probe","name":"Probe"}],
                "containers":[{"id":"net","contains":["probe"],"column":"far"}],
                "relations":[{"from":"gate","to":"vault"},{"from":"vault","to":"store"}]}"#,
        );
        assert_eq!(
            cell_containers(&spec),
            owned(&[("column:net", "", &["gate"]), ("column:store", "", &["vault"]), ("far", "", &["store", "net"])])
        );
        let graph = crate::graph::DiagramGraph::from_spec(&spec).unwrap();
        let index = |id: &str| graph.containers.iter().position(|container| container.id == id).unwrap();
        assert!(graph.containers[index("far")].children == [index("net")]);
        assert!(["column:net", "column:store", "far"].iter().all(|id| graph.containers[index(id)].parent.is_none()));
        let genes = crate::placement::seeding::initial_placement(&graph, 1, &crate::settings::Settings::for_tests().placement);
        assert!(crate::placement::seeding::placement_is_valid(&graph, &genes));
    }

    /// A cell id taken by a node and by its marked form too gets a number.
    #[test]
    fn a_cell_id_taken_twice_gets_a_number() {
        let spec = spec_from_json(
            r#"{"grid":{"rows":[{"id":"crew"},{"id":"port"}]},
                "nodes":[{"id":"crew","name":"Crew","row":"port"},{"id":"row:crew","name":"Marked","row":"port"},
                         {"id":"pilot","name":"Pilot","row":"crew"}]}"#,
        );
        assert_eq!(cell_containers(&spec), owned(&[("row:crew:2", "", &["pilot"]), ("port", "", &["crew", "row:crew"])]));
    }

    /// The two bindings of a table: bands in the order of the grid, an empty row and an empty column are no bands;
    /// lanes have one column band holding every lane.
    #[test]
    fn bindings_leave_empty_bands_out() {
        let spec = spec_from_json(
            r#"{"grid":{"rows":[{"id":"crew"},{"id":"idle"},{"id":"port"}],
                        "columns":[{"id":"load"},{"id":"spare"},{"id":"fly"}]},
                "nodes":[{"id":"c","name":"C","row":"port","column":"fly"},{"id":"a","name":"A","row":"crew","column":"load"},
                         {"id":"b","name":"B","row":"crew","column":"fly"}]}"#,
        );
        let graph = crate::graph::DiagramGraph::from_spec(&spec).unwrap();
        let index = |id: &str| graph.containers.iter().position(|container| container.id == id).unwrap();
        // The members of every band, each of one band.
        let bands = |binding: &Binding| -> Vec<Vec<usize>> {
            assert!(binding.members.iter().all(|member| member.first == member.last));
            (0..binding.count).map(|band| binding.members.iter().filter(|member| member.first == band).map(|member| member.container).collect()).collect()
        };
        let [rows, columns] = &graph.grid_bindings[..] else { panic!("two bindings") };
        assert_eq!((rows.axis, rows.extent, columns.axis, columns.extent), (Axis::Down, Extent::Full, Axis::Right, Extent::Full));
        assert_eq!(bands(rows), [vec![index("crew/load"), index("crew/fly")], vec![index("port/fly")]]);
        assert_eq!(bands(columns), [vec![index("crew/load")], vec![index("crew/fly"), index("port/fly")]]);
        let lanes = spec_from_json(
            r#"{"grid":{"rows":[{"id":"crew"},{"id":"port"}]},
                "nodes":[{"id":"a","name":"A","row":"crew"},{"id":"b","name":"B","row":"port"}]}"#,
        );
        let graph = crate::graph::DiagramGraph::from_spec(&lanes).unwrap();
        assert_eq!(bands(&graph.grid_bindings[0]), [vec![0], vec![1]]);
        assert_eq!(bands(&graph.grid_bindings[1]), [vec![0, 1]]);
    }

    /// A placement with the lanes out of order is invalid, and repair moves the late lane back after the one before
    /// it; the initial placements stand the cells as a matrix in spec order.
    #[test]
    fn repair_puts_the_bands_back_in_order() {
        let spec = spec_from_json(
            r#"{"grid":{"rows":[{"id":"crew"},{"id":"port"},{"id":"yard"}],"columns":[{"id":"load"},{"id":"fly"}]},
                "nodes":[{"id":"a","name":"A","row":"crew","column":"load"},{"id":"b","name":"B","row":"port","column":"fly"},
                         {"id":"c","name":"C","row":"yard","column":"load"},{"id":"d","name":"D","row":"yard","column":"fly"}],
                "relations":[{"from":"a","to":"b"},{"from":"b","to":"c"},{"from":"c","to":"d"}]}"#,
        );
        let graph = crate::graph::DiagramGraph::from_spec(&spec).unwrap();
        let settings = crate::settings::Settings::for_tests();
        let in_order = |genes: &crate::genes::Genes| {
            let rects: Vec<_> = crate::flows::all_bound_rects(&graph, genes).into_iter().map(Some).collect();
            graph.grid_bindings.iter().all(|binding| crate::flows::first_violation(binding, &rects).is_none())
        };
        for seed in 0..20 {
            let genes = crate::placement::seeding::initial_placement(&graph, seed, &settings.placement);
            assert!(crate::placement::seeding::placement_is_valid(&graph, &genes) && in_order(&genes), "seed {seed}");
        }
        let mut genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
        // The row of crew goes under the row of yard.
        (genes.row, genes.column) = (vec![5, 1, 2, 2], vec![0, 1, 0, 1]);
        assert!(!crate::placement::seeding::placement_is_valid(&graph, &genes));
        let repaired = crate::flows::repair(&graph, &genes, crate::placement::seeding::placement_is_valid).expect("repaired");
        assert!(in_order(&repaired));
        assert!(repaired.row[0] < repaired.row[1] && repaired.row[1] < repaired.row[2]);
    }

    /// A soft flow against the order of the grid is an error naming the flow, its two items and their bands; a flow
    /// along it, or one that may turn, is not.
    #[test]
    fn a_flow_against_the_grid_is_an_error() {
        let spec = |grid: &str, kind: &str, items: &str| -> Result<(), String> {
            let text = format!(
                r#"{{"grid":{grid},"nodes":[{{"id":"a","name":"A","row":"crew","column":"load"}},
                    {{"id":"b","name":"B","row":"port","column":"fly"}}],
                    "flows":[{{"id":"f","kind":"{kind}","items":{items}}}]}}"#
            );
            let spec: DiagramSpec = serde_json::from_str(&text).unwrap();
            crate::spec::validate_spec(&spec)
        };
        let table = r#"{"rows":[{"id":"crew"},{"id":"port"}],"columns":[{"id":"load"},{"id":"fly"}]}"#;
        assert_eq!(
            spec(table, "top-to-bottom", r#"["b","a"]"#),
            Err("flow f: b lies in row port, below a in row crew — the grid fixes the order of its rows".to_string())
        );
        assert_eq!(
            spec(table, "left-to-right", r#"["b","a"]"#),
            Err("flow f: b lies in column fly, right of a in column load — the grid fixes the order of its columns".to_string())
        );
        assert!(spec(table, "left-to-right-top-to-bottom", r#"["b","a"]"#).is_err());
        assert!(spec(table, "auto", r#"["b","a"]"#).is_err());
        for kind in ["top-to-bottom", "left-to-right", "left-to-right-top-to-bottom", "auto"] {
            assert_eq!(spec(table, kind, r#"["a","b"]"#), Ok(()), "{kind}");
        }
        // A backward kind reads the bands the other way and names the same pair.
        assert_eq!(
            spec(table, "bottom-to-top", r#"["a","b"]"#),
            Err("flow f: b lies in row port, below a in row crew — the grid fixes the order of its rows".to_string())
        );
        assert_eq!(
            spec(table, "right-to-left", r#"["a","b"]"#),
            Err("flow f: b lies in column fly, right of a in column load — the grid fixes the order of its columns".to_string())
        );
        for kind in ["bottom-to-top", "right-to-left"] {
            assert_eq!(spec(table, kind, r#"["b","a"]"#), Ok(()), "{kind}");
        }
        // Up a row but right a column: `auto` may still go right.
        let crossed = r#"{"rows":[{"id":"port"},{"id":"crew"}],"columns":[{"id":"load"},{"id":"fly"}]}"#;
        assert!(spec(crossed, "auto", r#"["a","b"]"#).is_ok());
        assert!(spec(crossed, "top-to-bottom", r#"["a","b"]"#).is_err());
    }

    /// Frames in `auto` for one dimension with plain titles; a description, a picture, two dimensions or `table`
    /// make a table.
    #[test]
    fn the_drawing_follows_the_titles() {
        let grid = |text: &str| serde_json::from_str::<SpecGrid>(text).unwrap();
        assert_eq!(drawing(&grid(r#"{"rows":[{"id":"a"}]}"#)), Drawing::Frames);
        assert_eq!(drawing(&grid(r#"{"rows":[{"id":"a","description":"d"}]}"#)), Drawing::Table);
        assert_eq!(drawing(&grid(r#"{"columns":[{"id":"a","picture":"p"}]}"#)), Drawing::Table);
        assert_eq!(drawing(&grid(r#"{"rows":[{"id":"a"}],"columns":[{"id":"b"}]}"#)), Drawing::Table);
        assert_eq!(drawing(&grid(r#"{"rows":[{"id":"a"}],"drawing":"table"}"#)), Drawing::Table);
    }

    /// Every error and every warning of a map, each with its message: a spec of one node or two over a small grid.
    #[test]
    fn a_map_reads_with_its_messages() {
        let node = r#"{"id":"n","name":"N","area":"a"}"#;
        let two = r#"{"id":"n","name":"N","area":"a"},{"id":"m","name":"M","area":"b"}"#;
        let bands = r#""rows":[{"id":"r1"},{"id":"r2"}],"columns":[{"id":"c1"},{"id":"c2"}]"#;
        // The grid, the nodes, the rest of the spec; the messages of a valid spec are its warnings.
        let cases: &[(&str, &str, &str, Result<&[&str], &str>)] = &[
            (r#""area_map":["a a","b"]"#, node, "", Err("grid: area_map line 2 has 1 word, line 1 has 2")),
            (r#""columns":[{"id":"c1"},{"id":"c2"}],"area_map":["a b","a"]"#, node, "", Err("grid: area_map line 2 has 1 word, the columns are 2")),
            (r#""rows":[{"id":"r1"},{"id":"r2"}],"area_map":["a"]"#, node, "", Err("grid: area_map has 1 line, the rows are 2")),
            (r#""area_map":[""]"#, node, "", Err("grid: area_map line 1 has no words")),
            (r#""area_map":["a [b c"]"#, node, "", Err("grid: area_map line 1: an unclosed [ at word 2")),
            (r#""area_map":["a []"]"#, node, "", Err("grid: area_map line 1: an empty [] at word 2")),
            (r#""area_map":["[.]"]"#, node, "", Err("grid: area_map line 1: [.] — write . bare at word 1")),
            (r#""area_map":["a b[c"]"#, node, "", Err("grid: area_map line 1: a [ inside a word at word 2")),
            (r#""area_map":["[a [b]"]"#, node, "", Err("grid: area_map line 1: a [ inside a name at word 1")),
            (r#""area_map":["[a]b"]"#, node, "", Err("grid: area_map line 1: no space after ] at word 1")),
            (r#""area_map":["a b","b a"]"#, node, "", Err("grid: area a is not a rectangle: rows 1–2, columns 1–2 hold other cells")),
            (r#""area_map":["a a","a b"]"#, node, "", Err("grid: area a is not a rectangle: rows 1–2, columns 1–2 hold other cells")),
            (r#""area_map":["a"],"areas":[{"id":"x"}]"#, node, "", Err("grid: area x is described but area_map does not name it")),
            (r#""rows":[{"id":"r1"}],"areas":[{"id":"a"}]"#, node, "", Err("grid: areas need an area_map")),
            (r#""rows":[{"id":"a"}],"area_map":["a"]"#, node, "", Err("grid: area a shares its id with a row")),
            (r#""columns":[{"id":"a"}],"area_map":["a"]"#, node, "", Err("grid: area a shares its id with a column")),
            (r#""area_map":["a"],"areas":[{"id":"."}]"#, node, "", Err("grid: area \".\" — the id . marks a cell in no area")),
            (r#""area_map":["a"],"areas":[{"id":" a"}]"#, node, "", Err("grid: area \" a\" — an id has no leading or trailing space")),
            (r#""area_map":["a"],"areas":[{"id":"a"},{"id":"a"}]"#, node, "", Err("grid: area a is listed twice")),
            (r#""area_map":["a"]"#, r#"{"id":"n","name":"N","area":"b"}"#, "", Err("node n: unknown area b")),
            (&format!(r#"{bands},"area_map":["a a","b b"]"#), r#"{"id":"n","name":"N","area":"a","row":"r1"}"#, "", Err("node n: area a and row r1 — name one place")),
            (&format!(r#"{bands},"area_map":["a a","b b"]"#), r#"{"id":"n","name":"N","row":"r1","column":"c1"}"#, "", Err("node n: row r1, column c1 lies in area a — write \"area\": \"a\"")),
            (r#""columns":[{"id":"c1"},{"id":"c2"}],"area_map":["a b"]"#, r#"{"id":"n","name":"N","row":"r1"}"#, "", Err("node n: row r1 — the grid has no rows; name an area")),
            (r#""area_map":["a"]"#, r#"{"id":"n","name":"N"}"#, "", Err("node n: no area — every node of a grid without rows names its area")),
            (r#""area_map":["a b"]"#, two, r#","containers":[{"id":"d","contains":["n","m"]}]"#, Err("container d: its nodes lie in areas a and b")),
            (r#""area_map":["a b"]"#, two, r#","flows":[{"id":"f","kind":"row","items":["n","m"]}]"#, Err("flow f: a row flow keeps its items in one area; n and m lie in different areas")),
            (r#""area_map":["b","a"]"#, two, r#","flows":[{"id":"f","kind":"top-to-bottom","items":["n","m"]}]"#, Err("flow f: n lies in area a, below m in area b — the grid fixes the order of its rows")),
            (r#""area_map":["a b"]"#, node, "", Ok(&["grid: area b holds no node"])),
            (r#""area_map":["a ."]"#, node, "", Ok(&["grid: area_map line 1, word 2: a cell in no area of a grid without rows or columns stays empty"])),
            (r#""area_map":["a a","a a"]"#, node, "", Ok(&["grid: area a covers the whole grid; a container does the same"])),
            (r#""area_map":["a b"]"#, two, r#","flows":[{"id":"f","kind":"left-to-right","items":["n","m"]}]"#, Ok(&[])),
        ];
        for (grid, nodes, rest, expected) in cases {
            let text = format!(r#"{{"grid":{{{grid}}},"nodes":[{nodes}]{rest}}}"#);
            let mut spec: DiagramSpec = serde_json::from_str(&text).unwrap();
            let got = crate::spec::validate_spec(&spec).map(|()| {
                expand(&mut spec);
                crate::spec::field_warnings(&spec)
            });
            let want = expected.map(|messages| messages.iter().map(|message| message.to_string()).collect::<Vec<_>>()).map_err(str::to_string);
            assert_eq!(got, want, "{text}");
        }
        let mut gantt = spec_from_json(&format!(r#"{{"grid":{{"area_map":["a"]}},"nodes":[{node}]}}"#));
        gantt.grid = None;
        assert_eq!(refuse(&gantt, "a Gantt chart has no grid"), Err("node n: area — a Gantt chart has no grid".to_string()));
    }

    /// A merged table and a canvas: a container per area that holds a node, in the order of the areas, with the id,
    /// the title, the spans and the members of its area; a plain cell as before.
    #[test]
    fn areas_expand_into_containers_with_spans() {
        let areas = |spec: &DiagramSpec| -> Vec<(String, String, GridArea, Vec<String>)> {
            let own = |container: &SpecContainer| (container.id.clone(), container.label.clone().unwrap_or_default());
            spec.containers
                .iter()
                .filter_map(|container| container.area.map(|area| (own(container), area, container.contains.clone())))
                .map(|((id, label), area, contains)| (id, label, area, contains))
                .collect()
        };
        let span = |first: usize, last: usize| Some(BandSpan { first, last });
        let spec = spec_from_json(
            r#"{"grid":{"rows":[{"id":"front"},{"id":"back"},{"id":"base"}],
                        "columns":[{"id":"order"},{"id":"pay"},{"id":"ship"}],
                        "area_map":[".       .       .","billing billing .","core    core    core"],
                        "areas":[{"id":"billing","label":"Billing system","type":"backend"}]},
                "nodes":[{"id":"cart","name":"Cart","row":"front","column":"order"},
                         {"id":"invoice","name":"Invoice","area":"billing"},{"id":"queue","name":"Queue","area":"core"}]}"#,
        );
        let owned = |members: &[&str]| members.iter().map(|member| member.to_string()).collect::<Vec<_>>();
        assert_eq!(
            areas(&spec),
            [
                ("front/order".to_string(), String::new(), GridArea { row: span(0, 0), column: span(0, 0) }, owned(&["cart"])),
                ("billing".to_string(), "Billing system".to_string(), GridArea { row: span(1, 1), column: span(0, 1) }, owned(&["invoice"])),
                ("core".to_string(), "core".to_string(), GridArea { row: span(2, 2), column: span(0, 2) }, owned(&["queue"])),
            ]
        );
        let billing = spec.containers.iter().find(|container| container.id == "billing").unwrap();
        assert_eq!((billing.container_type.as_deref(), billing.line), (Some("backend"), Some(LineStyle::Dashed)));
        assert_eq!(drawing(spec.grid.as_ref().unwrap()), Drawing::Table);
        // The row and the column that no area holds a node in are empty bands; none lies inside a span.
        assert!(empty_bands(&spec).is_empty());
        let canvas = spec_from_json(
            r#"{"grid":{"area_map":["Problem [Our solution] Value Channels","Costs   Costs          Costs Costs"]},
                "nodes":[{"id":"pain","name":"Slow refunds","area":"Problem"},{"id":"fix","name":"Instant credit","area":"Our solution"}]}"#,
        );
        assert_eq!(
            areas(&canvas),
            [
                ("Problem".to_string(), "Problem".to_string(), GridArea { row: span(0, 0), column: span(0, 0) }, owned(&["pain"])),
                ("Our solution".to_string(), "Our solution".to_string(), GridArea { row: span(0, 0), column: span(1, 1) }, owned(&["fix"])),
            ]
        );
        assert_eq!(drawing(canvas.grid.as_ref().unwrap()), Drawing::Table);
    }
}
