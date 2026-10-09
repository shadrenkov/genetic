//! Defect table: every score term, the defect it yields, the main move that fixes the defect and the fallback moves
//! with the reason each is kept. The search (`move_chances`, the choice of a defect), `genetic try --defects` and
//! `genetic defects-table` read this one table.

use crate::fans::is_block;
use crate::genes::Genes;
use crate::graph::DiagramGraph;
use crate::mutations::{Goals, Mutation, Pick};
use crate::score::{Defect, DefectKind, Score};
use crate::settings::SearchSettings;

/// Which defects of a kind a row covers: some kinds pick their moves by the state of the fan or by containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    Always,
    /// The fan is a block: members side by side, not split.
    FanBlock,
    /// The fan is not a block now but may become one.
    FanBlockable,
    /// The fan can not be a block.
    FanLoose,
    /// The defect names containers.
    WithContainers,
    /// The defect names no containers.
    WithoutContainers,
    /// The layout has added rails.
    AddedRails,
}

impl Case {
    pub fn name(self) -> &'static str {
        match self {
            Case::Always => "",
            Case::FanBlock => "block",
            Case::FanBlockable => "blockable",
            Case::FanLoose => "loose",
            Case::WithContainers => "containers",
            Case::WithoutContainers => "nodes",
            Case::AddedRails => "rails",
        }
    }

    fn fits(self, graph: &DiagramGraph, genes: &Genes, defect: &Defect) -> bool {
        let fan = || defect.fan.expect("a fan defect names the fan");
        match self {
            Case::Always => true,
            Case::FanBlock => is_block(graph, genes, fan()),
            Case::FanBlockable => !is_block(graph, genes, fan()) && graph.fans[fan()].blockable,
            Case::FanLoose => !graph.fans[fan()].blockable,
            Case::WithContainers => !defect.containers.is_empty(),
            Case::WithoutContainers => defect.containers.is_empty(),
            Case::AddedRails => genes.total_extra_rails() > 0,
        }
    }
}

/// A move of a defect and why it is there. The main move is the one meant to fix the defect; a fallback says when the
/// main move can not.
pub struct MoveEntry {
    pub mutation: Mutation,
    pub main: bool,
    /// The main move of its row only while `reroute orders` is off; with it the row's main is `reroute orders`.
    pub yields_to_orders: bool,
    pub why: &'static str,
}

impl MoveEntry {
    /// Whether the settings keep the move in its row.
    pub fn enabled(&self, settings: &SearchSettings) -> bool {
        match self.mutation {
            CompactOuter => settings.unified.compact_outer,
            RerouteOrders => settings.unified.reroute_orders,
            _ => true,
        }
    }

    /// Whether the move is the main one of its row under these settings.
    pub fn is_main(&self, settings: &SearchSettings) -> bool {
        if self.yields_to_orders {
            !settings.unified.reroute_orders
        } else {
            self.main
        }
    }

    /// Whether the search draws the move for this defect: the settings keep it, and a move that needs a container
    /// or a fan block among the culprits has one.
    pub fn fits(&self, graph: &DiagramGraph, genes: &Genes, defect: &Defect, settings: &SearchSettings) -> bool {
        self.enabled(settings)
            && match self.mutation {
                PlaceFanOfEnd => !crate::mutations::culprit_blocks(graph, genes, defect).is_empty(),
                CompactOuter => !crate::mutations::sparse_outer_sides(graph, genes, defect).is_empty(),
                _ => true,
            }
    }
}

const fn main(mutation: Mutation, why: &'static str) -> MoveEntry {
    MoveEntry { mutation, main: true, yields_to_orders: false, why }
}

const fn fallback(mutation: Mutation, why: &'static str) -> MoveEntry {
    MoveEntry { mutation, main: false, yields_to_orders: false, why }
}

/// The main move of a row while `reroute orders` is off, a fallback with it.
const fn main_unless_orders(mutation: Mutation, why: &'static str) -> MoveEntry {
    MoveEntry { mutation, main: true, yields_to_orders: true, why }
}

// The unit `move_unit` takes from a defect and its goals.
const NODE: Mutation = MoveUnit(Pick::Culprit, Goals::Cells);
const END: Mutation = MoveUnit(Pick::End, Goals::Cells);
const NODE_ALL: Mutation = MoveUnit(Pick::Culprit, Goals::All);
const END_ALL: Mutation = MoveUnit(Pick::End, Goals::All);
const BLOCK: Mutation = MoveUnit(Pick::Fan, Goals::Cells);
const CONTAINER: Mutation = MoveUnit(Pick::Container, Goals::Cells);
const CONTAINER_NODE: Mutation = MoveUnit(Pick::ContainerNode, Goals::Cells);

/// One row: a defect kind (and case), the score terms it covers, its culprits and moves. Moves keep the order the
/// search draws them in.
pub struct DefectRow {
    pub kind: DefectKind,
    pub case: Case,
    /// Score terms whose points this defect carries.
    pub parts: &'static [&'static str],
    /// When the defect appears and what its penalty is.
    pub what: &'static str,
    /// Culprits the moves pick their targets from.
    pub culprits: &'static str,
    pub moves: &'static [MoveEntry],
    /// The defect appears only with `score.complete_defects`.
    pub complete_only: bool,
}

impl DefectRow {
    /// The row's name: the defect kind, with the case if the kind has several rows — `fan loose`.
    pub fn name(&self) -> String {
        if self.case == Case::Always {
            self.kind.name().to_string()
        } else {
            format!("{} {}", self.kind.name(), self.case.name())
        }
    }

    /// The chance that the row's defect is answered by one of its fallbacks.
    pub fn fallback_chance(&self, settings: &SearchSettings) -> f64 {
        let chances = &settings.unified.fallback_chances;
        if chances.is_empty() {
            return settings.unified.fallback_chance;
        }
        chances
            .get(&self.name())
            .or_else(|| chances.get(self.kind.name()))
            .copied()
            .unwrap_or(settings.unified.fallback_chance)
    }
}

use Mutation::*;

/// The table. Defects without a move have an empty move list and say why in `what`.
pub static DEFECTS: &[DefectRow] = &[
    DefectRow {
        kind: DefectKind::Unrouted,
        case: Case::Always,
        parts: &["unrouted"],
        what: "a relation found no route",
        culprits: "both ends, the relation",
        moves: &[
            main(RerouteOrders, "a relation routed earlier took the port or the room: another order lets this one go first"),
            main_unless_orders(NODE, "the ends stand where no corridor can hold the route"),
            fallback(RerouteAddRails, "the corridor is a rail too narrow for the route"),
            fallback(RerouteNear, "other lines took the corridor: routed again together"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::ComplexRoute,
        case: Case::Always,
        parts: &["bends", "detour", "frameCrossing"],
        what: "three or more bends, a detour beyond detour_allowance or an extra frame crossing",
        culprits: "both ends, the relation",
        moves: &[
            main(NODE, "an end in another cell straightens the route"),
            fallback(RerouteSides, "the route turns around its own node: another port side"),
            fallback(RerouteNear, "other lines force the detour: routed again together"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::Step,
        case: Case::Always,
        parts: &["bends"],
        what: "one or two bends of a route that is not complex",
        culprits: "both ends, the relation",
        moves: &[
            main(NODE, "an end on its neighbour's line makes the route straight"),
            fallback(RerouteSides, "ports on facing sides make a step of two bends; another side makes one"),
        ],
        complete_only: true,
    },
    DefectRow {
        kind: DefectKind::Crossing,
        case: Case::Always,
        parts: &["crossings", "junction", "parallel"],
        what: "lines of two groups cross, a fork and a merge meet in one point, or lines run side by side on several rails of one corridor",
        culprits: "the relations of both groups; for parallel lines — the relations of the corridor",
        moves: &[
            fallback(RerouteNear, "the lines routed again together go around each other"),
            main(END_ALL, "the order of the nodes forces the crossing: an end moves or trades places"),
            fallback(PlaceFanOfEnd, "the ends of a fan block stand in the wrong order or on the wrong side"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::Reverse,
        case: Case::Always,
        parts: &["direction"],
        what: "the target stands left of the source",
        culprits: "both ends, the relation",
        moves: &[
            main(NODE_ALL, "the target to the right of the source; the ends trade places when no free cell is right"),
            fallback(PlaceFanOfEnd, "an end in a fan block: the block on the other side of its shared node"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::Direction,
        case: Case::Always,
        parts: &["direction"],
        what: "the target stands above, below or diagonally from the source, not left",
        culprits: "both ends, the relation",
        moves: &[
            main(NODE_ALL, "an end on the line of the other end, to the right; the ends trade places when no cell is free"),
        ],
        complete_only: true,
    },
    DefectRow {
        kind: DefectKind::Arrow,
        case: Case::Always,
        parts: &["arrow"],
        what: "the last segment points against where the target stands",
        culprits: "the target, the relation",
        moves: &[
            main(RerouteSides, "another port side of the relation turns its last segment"),
            fallback(RerouteNear, "other lines hold the side: routed again together"),
        ],
        complete_only: true,
    },
    DefectRow {
        kind: DefectKind::SharedPort,
        case: Case::Always,
        parts: &["sharedPort", "parallelSharedPort", "mixedPort"],
        what: "several groups at one port; with an entry and an exit at the port — mixedPort",
        culprits: "the port's node, all relations of the port",
        moves: &[
            main(END, "the other end stands so that every side leads through the port"),
            fallback(RerouteSidesAny, "one relation of the port can take another port side"),
            fallback(RerouteNear, "the port was the only free way: routed again together"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::SplitMisaligned,
        case: Case::Always,
        parts: &["splitMisaligned"],
        what: "relations of one port turn off a shared segment in one cell on different rails",
        culprits: "the two relations",
        moves: &[
            main(RerouteNear, "routed again together, the relations turn off at one point"),
            fallback(RerouteSidesAny, "a relation leaves the shared segment by another port side"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::Fan,
        case: Case::FanBlock,
        parts: &["fan", "fanComb", "fanSides"],
        what: "a fan block off its shared node: spread, holes, no trunk, comb, odd sides",
        culprits: "the shared node, the members, the fan",
        moves: &[
            main(PlaceFanBlock, "puts the whole block opposite the shared node"),
            fallback(BLOCK, "the block a cell off its place: a shift"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::Fan,
        case: Case::FanBlockable,
        parts: &["fan", "fanComb", "fanSides", "fanSplit"],
        what: "a fan that is not a block: split, spread, holes, no trunk, comb, odd sides",
        culprits: "the shared node, the members, the fan",
        moves: &[
            main(PlaceFan, "makes the members a block next to the shared node"),
            fallback(PlaceFanLine, "lines the members up without making a block"),
            fallback(NODE, "a single member out of line"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::Fan,
        case: Case::FanLoose,
        parts: &["fan", "fanComb", "fanSides"],
        what: "a fan that can not be a block: spread, holes, no trunk, comb, odd sides",
        culprits: "the shared node, the members, the fan",
        moves: &[
            // The member line is on the path of a winner to the best pit, though it is rarely better than its
            // parent; the member move alone as the main one leaves about half of the seeds short of that pit.
            main(PlaceFanLine, "lines the members up opposite the shared node"),
            fallback(NODE, "a single member out of line"),
            fallback(RerouteNear, "no trunk: the fan's lines routed again together"),
            fallback(RerouteFanSide, "members entered from different sides"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::FarFan,
        case: Case::FanBlock,
        parts: &["length"],
        what: "a fan block in a line lines away from the shared node: the rails of the lines between",
        culprits: "the shared node, the members, the fan",
        moves: &[
            main(PlaceFanBlock, "puts the block next to the shared node"),
            fallback(BLOCK, "the block a cell closer to the shared node: a shift"),
        ],
        complete_only: true,
    },
    DefectRow {
        kind: DefectKind::FarFan,
        case: Case::FanLoose,
        parts: &["length"],
        what: "fan members in a line lines away from the shared node: the rails of the lines between",
        culprits: "the shared node, the members, the fan",
        moves: &[main(NODE, "the shared node or a member closer to the other side")],
        complete_only: true,
    },
    DefectRow {
        kind: DefectKind::Length,
        case: Case::Always,
        parts: &["length", "sharedLength"],
        what: "the length share of a group of lines: a relation or a fan, less a far fan block",
        culprits: "the ends of the group's relations, its relations",
        moves: &[
            main(NODE, "an end next to its neighbours shortens the lines"),
            fallback(PlaceFanOfEnd, "the group of lines is a fan block: the block beside its shared node"),
            fallback(Compact, "an end a cell closer, the cell freed by a chain; the lines between are long for free space"),
        ],
        complete_only: true,
    },
    DefectRow {
        kind: DefectKind::Label,
        case: Case::Always,
        parts: &["labelMissing"],
        what: "a label found no place",
        culprits: "the ends of the label's relations, the relations",
        moves: &[
            main(RerouteAddRails, "widens the corridor so the label fits"),
            fallback(RerouteNear, "other lines take the room: routed again together"),
            fallback(RerouteSides, "another port side gives the relation a longer straight piece"),
            fallback(NODE, "the ends too close for a label"),
            fallback(RerouteOrders, "a relation routed earlier took the room: another order lets this one go first"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::LabelPoor,
        case: Case::Always,
        parts: &["labels"],
        what: "a placed label above label_bad_threshold; with complete defects — any label off its best place",
        culprits: "both ends, the relation",
        moves: &[
            fallback(RerouteNear, "routed again, the relation gets a better piece for the label"),
            main(NODE, "the ends too close for a good piece"),
            fallback(RerouteAddRails, "the corridor too narrow for the label"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::FanLabelLeaf,
        case: Case::Always,
        parts: &["fanLabelLeaf"],
        what: "the shared label of a fan with a root off that root: on the spine past the first branch or on a leaf",
        culprits: "the shared node, the fan's relations, the fan",
        moves: &[
            main(RerouteNear, "other lines or labels take the room at the root: routed again together"),
            fallback(RerouteAddRails, "a wider corridor at the shared node makes the root long enough for the label"),
            fallback(RerouteFanSide, "another side of the shared node gives a longer root"),
            fallback(NODE, "the shared node too close to the members for a root with a label"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::Frame,
        case: Case::Always,
        parts: &["frames", "frameAlign", "frameSize", "flowSize", "flowLine"],
        what: "frames too close, sibling frames off line or of different size, flow containers of different size or off one line",
        culprits: "the containers and their nodes",
        moves: &[
            main(CONTAINER, "moves a whole container"),
            fallback(CONTAINER_NODE, "one node of a container changes the frame's size"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::ContainerEmpty,
        case: Case::Always,
        parts: &["containerEmpty", "sparseLine", "size"],
        what: "empty cells inside a frame; empty cells of a line without a main relation, a flow item or a fan's shared node, with no container; without complete defects also size beyond comfort, with no container",
        culprits: "the container's nodes; for a sparse line — its nodes; for size — all nodes",
        moves: &[
            main(NODE, "a node of the container into the empty cell"),
            fallback(Compact, "empty lines across the whole layout"),
            fallback(CompactOuter, "the empty cells lie on an outermost line of the layout: the line goes inward"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::FlowGap,
        case: Case::WithContainers,
        parts: &["flowGap"],
        what: "a gap between neighbouring flow items, one of them a container",
        culprits: "the items' nodes and containers",
        moves: &[
            fallback(NODE, "a node item next to its neighbour"),
            main(CONTAINER, "moves the container next to its neighbour in the flow"),
            fallback(Compact, "the gap is an empty line"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::FlowGap,
        case: Case::WithoutContainers,
        parts: &["flowGap"],
        what: "a gap between neighbouring flow items, both nodes",
        culprits: "the items' nodes",
        moves: &[
            main(NODE_ALL, "a node next to its neighbour in the flow; the neighbour's cell is taken: trade places"),
            fallback(Compact, "the gap is an empty line"),
        ],
        complete_only: false,
    },
    DefectRow {
        kind: DefectKind::ExcessSpace,
        case: Case::AddedRails,
        parts: &["area", "rows", "size", "expansion"],
        what: "area, rows and size above the lower bound of the spec, and added rails, in a layout with added rails",
        culprits: "nodes on the outer lines",
        moves: &[
            main(RerouteDropRails, "takes added rails off a corridor"),
            fallback(Compact, "the rails are needed: removes empty lines, pulls all units towards each side"),
            fallback(NODE, "a node off an outer line empties it"),
        ],
        complete_only: true,
    },
    DefectRow {
        kind: DefectKind::ExcessSpace,
        case: Case::Always,
        parts: &["area", "rows", "size", "expansion"],
        what: "area, rows and size above the lower bound of the spec, and added rails",
        culprits: "nodes on the outer lines",
        moves: &[
            main(Compact, "removes empty lines, pulls all units towards each side"),
            fallback(NODE, "a node off an outer line empties it"),
        ],
        complete_only: true,
    },
    DefectRow {
        kind: DefectKind::Any,
        case: Case::Always,
        parts: &[],
        what: "not a defect: the search's random move",
        culprits: "one random node",
        moves: &[main(NODE, "random move")],
        complete_only: false,
    },
];

/// The row of a defect.
pub fn row_of(graph: &DiagramGraph, genes: &Genes, defect: &Defect) -> &'static DefectRow {
    DEFECTS
        .iter()
        .find(|row| row.kind == defect.kind && row.case.fits(graph, genes, defect))
        .expect("every defect kind has a row")
}

/// Debugging: `GENETIC_MAIN="label=MoveUnit(Culprit, Cells);fan loose=PlaceFanLine"` names the main move of rows for
/// the search instead of the table's.
fn debug_main(row: &DefectRow) -> Option<String> {
    static FORCED: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    let forced = FORCED.get_or_init(|| {
        std::env::var("GENETIC_MAIN")
            .unwrap_or_default()
            .split(';')
            .filter_map(|pair| pair.split_once('='))
            .map(|(row, name)| (row.trim().to_string(), name.trim().to_string()))
            .collect()
    });
    if forced.is_empty() {
        return None;
    }
    let name = row.name();
    forced
        .iter()
        .find(|(key, _)| *key == name)
        .or_else(|| forced.iter().find(|(key, _)| key == row.kind.name()))
        .map(|(_, name)| name.clone())
}

/// Moves of a defect in the order of the table, with the chance the search takes each. The main move of the row takes
/// all but `fallback_chance`, which the fallbacks share; a row whose main move does not fit shares the whole between
/// its fallbacks.
pub fn move_chances(
    graph: &DiagramGraph,
    genes: &Genes,
    defect: &Defect,
    settings: &SearchSettings,
) -> Vec<(Mutation, bool, f64)> {
    let row = row_of(graph, genes, defect);
    let entries: Vec<&MoveEntry> = row
        .moves
        .iter()
        .filter(|entry| entry.fits(graph, genes, defect, settings))
        .collect();
    let forced = debug_main(row);
    let is_main = |entry: &MoveEntry| match &forced {
        Some(name) => format!("{:?}", entry.mutation) == *name,
        None => entry.is_main(settings),
    };
    let mains = entries.iter().filter(|entry| is_main(entry)).count();
    let fallbacks = entries.len() - mains;
    let share = if fallbacks == 0 { 0.0 } else if mains == 0 { 1.0 } else { row.fallback_chance(settings) };
    entries
        .into_iter()
        .map(|entry| {
            let main = is_main(entry);
            let chance = if main {
                (1.0 - share) / mains as f64
            } else {
                share / fallbacks as f64
            };
            (entry.mutation, main, chance)
        })
        .collect()
}

/// The index of the move the search takes for a defect among `move_chances`.
pub fn pick_move(moves: &[(Mutation, bool, f64)], random: &mut crate::random::Random) -> usize {
    let chances: Vec<f64> = moves.iter().map(|(_, _, chance)| *chance).collect();
    random.weighted_index(&chances)
}

/// Defects the search chooses from: those with a move and a non-zero weight, the `defects_considered` heaviest by
/// penalty × kind weight, with these weights for the choice. Equal weights keep the order of the score's defects.
pub fn search_defects<'a>(
    graph: &DiagramGraph,
    genes: &Genes,
    score: &'a Score,
    settings: &SearchSettings,
) -> (Vec<&'a Defect>, Vec<f64>) {
    let mut weighted: Vec<(&Defect, f64)> = score
        .defects
        .iter()
        .filter_map(|defect| {
            let weight = settings.defect_weight(defect.kind.name());
            (weight > 0.0 && !row_of(graph, genes, defect).moves.is_empty()).then(|| (defect, defect.penalty * weight))
        })
        .collect();
    if !settings.defect_weights.is_empty() {
        weighted.sort_by(|first, second| second.1.total_cmp(&first.1));
    }
    weighted.truncate(settings.defects_considered);
    weighted.into_iter().unzip()
}

/// The table as JSON: one object per row, with the moves and the main move the settings leave in the row.
pub fn table_json(settings: &SearchSettings) -> serde_json::Value {
    serde_json::Value::Array(
        DEFECTS
            .iter()
            .map(|row| {
                let moves: Vec<&MoveEntry> = row.moves.iter().filter(|entry| entry.enabled(settings)).collect();
                let main = moves.iter().find(|entry| entry.is_main(settings));
                serde_json::json!({
                    "kind": row.kind.name(),
                    "case": row.case.name(),
                    "parts": row.parts,
                    "what": row.what,
                    "culprits": row.culprits,
                    "main": main.map(|entry| format!("{:?}", entry.mutation)),
                    "main_why": main.map(|entry| entry.why),
                    "fallback_chance": row.fallback_chance(settings),
                    "fallbacks": moves.iter().filter(|entry| !entry.is_main(settings)).map(|entry| serde_json::json!({
                        "move": format!("{:?}", entry.mutation),
                        "why": entry.why,
                    })).collect::<Vec<_>>(),
                    "search_order": moves.iter().map(|entry| format!("{:?}", entry.mutation)).collect::<Vec<_>>(),
                    "complete_only": row.complete_only,
                })
            })
            .collect(),
    )
}

/// The table as text: part → defect → main move → fallbacks, as the settings leave them.
pub fn table_text(settings: &SearchSettings) -> String {
    let mut out = String::new();
    for row in DEFECTS {
        let kind = if row.case == Case::Always {
            row.kind.name().to_string()
        } else {
            format!("{} ({})", row.kind.name(), row.case.name())
        };
        let moves: Vec<&MoveEntry> = row.moves.iter().filter(|entry| entry.enabled(settings)).collect();
        let main = moves
            .iter()
            .find(|entry| entry.is_main(settings))
            .map_or("no move".to_string(), |entry| format!("{:?}", entry.mutation));
        let fallbacks: Vec<String> = moves
            .iter()
            .filter(|entry| !entry.is_main(settings))
            .map(|entry| format!("{:?}", entry.mutation))
            .collect();
        out.push_str(&format!(
            "{:42} {:26} {:26} {}{}\n",
            row.parts.join(", "),
            kind,
            main,
            fallbacks.join(", "),
            if row.complete_only { "  [complete_defects]" } else { "" }
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    /// The price of a fan's shared label off the root is on by default.
    #[test]
    fn fan_label_leaf_is_priced_by_default() {
        assert!(Settings::for_tests().score.costs.fan_label_leaf > 0.0);
    }

    #[test]
    fn every_row_has_one_main_move() {
        let settings = Settings::for_tests().search;
        for row in DEFECTS {
            assert!(
                row.moves.is_empty() || row.moves.iter().filter(|entry| entry.is_main(&settings) && entry.enabled(&settings)).count() == 1,
                "{}: one main move",
                row.name()
            );
        }
    }
}
