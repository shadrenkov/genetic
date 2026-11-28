//! Defect table: every score term, the defect it yields, the main move that fixes the defect and the fallback moves
//! with the reason each is kept. The search (`move_chances`, the choice of a defect), `genetic try --defects` and
//! `genetic defects-table` read this one table.

use crate::bundles::{BundleSign, is_block};
use crate::genes::Genes;
use crate::graph::DiagramGraph;
use crate::mutations::{Goals, Mutation, Pick};
use crate::score::{Defect, DefectKind, Score, Term};
use crate::settings::SearchSettings;

/// Which defects of a kind a row covers: some kinds pick their moves by the state of the fan or by containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    Always,
    /// The fan is a block: members side by side, not split.
    FanBlock,
    /// The fan is not a block now but may become one: split or loose.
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
    pub why: &'static str,
    /// A correction: offered with `search.gene_free_routing` alone, by the correction loop.
    pub correction: bool,
}

/// A move that keeps the slots and routes relations anew: with `search.gene_free_routing` the correction loop's, not
/// the search's.
pub fn is_routing(mutation: Mutation) -> bool {
    matches!(
        mutation,
        RerouteNear
            | RerouteSides
            | RerouteSidesAny
            | RerouteFanSide
            | RerouteOtherPort
            | RerouteChainPorts
            | RerouteFreeSide
            | RerouteAddRails
            | RerouteDropRails
            | RerouteOrders
            | RerouteTrunk
    )
}

impl MoveEntry {
    /// Whether the settings keep the move in its row.
    pub fn enabled(&self, settings: &SearchSettings) -> bool {
        (!self.correction || settings.gene_free_routing)
            && match self.mutation {
                RerouteOtherPort => settings.more_ports,
                RerouteChainPorts => settings.more_ports,
                _ => true,
            }
    }

    /// Whether the search draws the move: the settings keep it, and with `search.gene_free_routing` it moves nodes.
    pub fn searched(&self, settings: &SearchSettings) -> bool {
        self.enabled(settings) && !(settings.gene_free_routing && is_routing(self.mutation))
    }

    /// Whether the move fits this defect: a move that needs a container or a fan block among the culprits has one.
    fn applies(&self, graph: &DiagramGraph, genes: &Genes, defect: &Defect) -> bool {
        match self.mutation {
            PlaceFanOfEnd => !crate::mutations::culprit_blocks(graph, genes, defect).is_empty(),
            JoinFan => defect.fan.is_some_and(|fan| crate::mutations::joins_in_place(graph, genes, fan)),
            _ => true,
        }
    }

    /// Whether the search draws the move for this defect: the settings keep it, and a move that needs a container
    /// or a fan block among the culprits has one.
    pub fn fits(&self, graph: &DiagramGraph, genes: &Genes, defect: &Defect, settings: &SearchSettings) -> bool {
        self.searched(settings) && self.applies(graph, genes, defect)
    }
}

const fn main(mutation: Mutation, why: &'static str) -> MoveEntry {
    MoveEntry { mutation, main: true, why, correction: false }
}

const fn fallback(mutation: Mutation, why: &'static str) -> MoveEntry {
    MoveEntry { mutation, main: false, why, correction: false }
}

/// A move of the correction loop alone (`search.gene_free_routing`): a fallback the search never draws.
const fn correction(mutation: Mutation, why: &'static str) -> MoveEntry {
    MoveEntry { mutation, main: false, why, correction: true }
}

// The unit `move_unit` takes from a defect and its goals.
const NODE: Mutation = MoveUnit(Pick::Culprit, Goals::Slots);
const END: Mutation = MoveUnit(Pick::End, Goals::Slots);
const NODE_ALL: Mutation = MoveUnit(Pick::Culprit, Goals::All);
const END_ALL: Mutation = MoveUnit(Pick::End, Goals::All);
const BLOCK: Mutation = MoveUnit(Pick::Fan, Goals::Slots);
const CONTAINER: Mutation = MoveUnit(Pick::Container, Goals::Slots);
const CONTAINER_NODE: Mutation = MoveUnit(Pick::ContainerNode, Goals::Slots);

/// One row: a defect kind (and case), the score terms it covers, its culprits and moves. Moves keep the order the
/// search draws them in.
pub struct DefectRow {
    pub kind: DefectKind,
    pub case: Case,
    /// When the defect appears and what its penalty is.
    pub what: &'static str,
    /// Culprits the moves pick their targets from.
    pub culprits: &'static str,
    pub moves: &'static [MoveEntry],
}

impl DefectRow {
    /// The score terms whose points this defect carries: the table of the terms (`score::Term`) names its kind.
    pub fn parts(&self) -> Vec<&'static str> {
        Term::ALL.iter().filter(|term| term.defects().contains(&self.kind)).map(|term| term.name()).collect()
    }

    /// The row's name: the defect kind, with the case if the kind has several rows — `fan loose`, or with its sign —
    /// `bundle side`.
    pub fn name(&self) -> String {
        if let DefectKind::Bundle(sign) = self.kind {
            format!("{} {}", self.kind.name(), sign.name())
        } else if self.case == Case::Always {
            self.kind.name().to_string()
        } else {
            format!("{} {}", self.kind.name(), self.case.name())
        }
    }

    /// The chance that the row's defect is answered by one of its fallbacks.
    pub fn fallback_chance(&self, settings: &SearchSettings) -> f64 {
        let chances = &settings.fallback_chances;
        if chances.is_empty() {
            return settings.fallback_chance;
        }
        chances
            .get(&self.name())
            .or_else(|| chances.get(self.kind.name()))
            .copied()
            .unwrap_or(settings.fallback_chance)
    }
}

use Mutation::*;

/// The table. Defects without a move have an empty move list and say why in `what`.
pub static DEFECTS: &[DefectRow] = &[
    DefectRow {
        kind: DefectKind::Unrouted,
        case: Case::Always,
        what: "a relation found no route, or a band no corridor that holds it whole",
        culprits: "both ends, the relation",
        moves: &[
            main(RerouteOrders, "a relation routed earlier took the port or the room: another order lets this one go first"),
            fallback(NODE, "the ends stand where no corridor can hold the route"),
            fallback(RerouteAddRails, "the corridor is a rail too narrow for the route"),
            fallback(RerouteNear, "other lines took the corridor: routed again together"),
        ],
    },
    DefectRow {
        kind: DefectKind::ComplexRoute,
        case: Case::Always,
        what: "three or more bends, a detour beyond detour_allowance or an extra frame crossing",
        culprits: "both ends, the relation",
        moves: &[
            main(NODE, "an end in another slot straightens the route"),
            fallback(RerouteSides, "the route turns around its own node: another port side"),
            fallback(RerouteNear, "other lines force the detour: routed again together"),
            fallback(RerouteOtherPort, "another port of the side — a row port of a tall node — removes a bend"),
            correction(RerouteAddRails, "the corridor of the straight route is a rail too narrow: the route goes around"),
        ],
    },
    DefectRow {
        kind: DefectKind::GridOutside,
        case: Case::Always,
        what: "a relation's line runs outside the outer rectangle of the author's grid: the rails outside",
        culprits: "both ends, the relation",
        moves: &[
            main(RerouteNear, "other lines took the room inside the grid: routed again together"),
            fallback(END, "an end in another slot opens a way inside the grid"),
            fallback(RerouteSides, "another port side leads the line inward"),
        ],
    },
    DefectRow {
        kind: DefectKind::Step,
        case: Case::Always,
        what: "one or two bends of a route that is not complex",
        culprits: "both ends, the relation",
        moves: &[
            main(NODE, "an end on its neighbour's line makes the route straight"),
            fallback(RerouteSides, "ports on facing sides make a step of two bends; another side makes one"),
            fallback(RerouteOtherPort, "another port of the side — a row port of a tall node — makes the route straight"),
        ],
    },
    DefectRow {
        kind: DefectKind::Crossing,
        case: Case::Always,
        what: "lines of two groups cross, a fork and a merge meet in one point, or lines run side by side on several rails of one corridor",
        culprits: "the relations of both groups; for parallel lines — the relations of the corridor",
        moves: &[
            fallback(RerouteNear, "the lines routed again together go around each other"),
            main(END_ALL, "the order of the nodes forces the crossing: an end moves or trades places"),
            fallback(PlaceFanOfEnd, "the ends of a fan block stand in the wrong order or on the wrong side"),
            fallback(RerouteOtherPort, "two lines cross by a node: one of them leaves by another port of the side"),
            correction(RerouteSides, "a line of the crossing laid out of or into another side of its node goes around the other line"),
        ],
    },
    DefectRow {
        kind: DefectKind::Reverse,
        case: Case::Always,
        what: "the target stands left of the source",
        culprits: "both ends, the relation",
        moves: &[
            main(NODE_ALL, "the target to the right of the source; the ends trade places when no free slot is right"),
            fallback(PlaceFanOfEnd, "an end in a fan block: the block on the other side of its shared node"),
        ],
    },
    DefectRow {
        kind: DefectKind::Direction,
        case: Case::Always,
        what: "the target stands above, below or diagonally from the source, not left",
        culprits: "both ends, the relation",
        moves: &[
            main(NODE_ALL, "an end on the line of the other end, to the right; the ends trade places when no slot is free"),
        ],
    },
    DefectRow {
        kind: DefectKind::Arrow,
        case: Case::Always,
        what: "the last segment points against where the target stands",
        culprits: "the target, the relation",
        moves: &[
            main(RerouteSides, "another port side of the relation turns its last segment"),
            fallback(RerouteNear, "other lines hold the side: routed again together"),
        ],
    },
    DefectRow {
        kind: DefectKind::SharedPort,
        case: Case::Always,
        what: "several groups at one port; with an entry and an exit at the port — mixedPort; a port of a side beyond its middle one in use — extraPort",
        culprits: "the port's node, all relations of the port",
        moves: &[
            main(END, "the other end stands so that every side leads through the port"),
            fallback(RerouteSidesAny, "one relation of the port can take another port side"),
            fallback(RerouteNear, "the port was the only free way: routed again together"),
            fallback(RerouteOtherPort, "an entry and an exit part to two ports of the side; an extra port joins the middle one"),
        ],
    },
    DefectRow {
        kind: DefectKind::SplitMisaligned,
        case: Case::Always,
        what: "relations of one port turn off a shared segment in one slot on different rails",
        culprits: "the two relations",
        moves: &[
            main(RerouteNear, "routed again together, the relations turn off at one point"),
            fallback(RerouteSidesAny, "a relation leaves the shared segment by another port side"),
        ],
    },
    DefectRow {
        kind: DefectKind::Fan,
        case: Case::FanBlock,
        what: "a fan block that breaks a sign of a bundle — port, side, trunk, crossing, line, gap, comb, center — or is off the shape of a fan: the sum",
        culprits: "the shared node, the members, the fan",
        moves: &[
            main(PlaceFanBlock, "puts the whole block opposite the shared node"),
            fallback(BLOCK, "the block a slot off its place: a shift"),
        ],
    },
    DefectRow {
        kind: DefectKind::Fan,
        case: Case::FanBlockable,
        what: "a fan that is not a block, split or loose, that breaks a sign of a bundle or is off the shape of a fan: the sum",
        culprits: "the shared node, the members, the fan",
        moves: &[
            main(PlaceFan, "makes the members a block next to the shared node"),
            fallback(JoinFan, "the members stand where a flow or the main path wants them: a split fan joins there, as a block or one tree"),
            fallback(PlaceFanLine, "lines the members up without making a block"),
            fallback(NODE, "a single member out of line"),
        ],
    },
    DefectRow {
        kind: DefectKind::Fan,
        case: Case::FanLoose,
        what: "a fan that can not be a block and breaks a sign of a bundle or is off the shape of a fan: the sum",
        culprits: "the shared node, the members, the fan",
        moves: &[
            // The member line is on the path of a winner to the best pit, though it is rarely better than its
            // parent; the member move alone as the main one leaves about half of the seeds short of that pit.
            main(PlaceFanLine, "lines the members up opposite the shared node"),
            fallback(NODE, "a single member out of line"),
            fallback(RerouteNear, "no trunk: the fan's lines routed again together"),
            fallback(RerouteFanSide, "members entered from different sides"),
            correction(RerouteSidesAny, "a member leaves by a side away from the trunk: another side joins it"),
        ],
    },
    DefectRow {
        kind: DefectKind::FarFan,
        case: Case::FanBlock,
        what: "a fan block in a line lines away from the shared node: the rails of the lines between",
        culprits: "the shared node, the members, the fan",
        moves: &[
            main(PlaceFanBlock, "puts the block next to the shared node"),
            fallback(BLOCK, "the block a slot closer to the shared node: a shift"),
        ],
    },
    DefectRow {
        kind: DefectKind::FarFan,
        case: Case::FanLoose,
        what: "fan members in a line lines away from the shared node: the rails of the lines between",
        culprits: "the shared node, the members, the fan",
        moves: &[main(NODE, "the shared node or a member closer to the other side")],
    },
    DefectRow {
        kind: DefectKind::FarFan,
        case: Case::FanBlockable,
        what: "members of a fan that is not a block, loose or split, in a line lines away from the shared node: the rails of the lines between",
        culprits: "the shared node, the members, the fan",
        moves: &[main(NODE, "the shared node or a member closer to the other side")],
    },
    DefectRow {
        kind: DefectKind::Length,
        case: Case::Always,
        what: "the length share of a group of lines: a relation or a fan, less a far fan block",
        culprits: "the ends of the group's relations, its relations",
        moves: &[
            main(NODE, "an end next to its neighbours shortens the lines"),
            fallback(PlaceFanOfEnd, "the group of lines is a fan block: the block beside its shared node"),
            fallback(Compact, "an end a slot closer, the slot freed by a chain; the lines between are long for free space"),
        ],
    },
    DefectRow {
        kind: DefectKind::Label,
        case: Case::Always,
        what: "a label found no place, or only a relaxed one",
        culprits: "the ends of the label's relations, the relations",
        moves: &[
            main(RerouteAddRails, "widens the corridor so the label fits"),
            fallback(RerouteNear, "other lines take the room: routed again together"),
            fallback(RerouteSides, "another port side gives the relation a longer straight piece"),
            fallback(NODE, "the ends too close for a label"),
            fallback(RerouteOrders, "a relation routed earlier took the room: another order lets this one go first"),
            correction(RerouteTrunk, "a fan member's piece before the trunk is too short: the trunk moves over"),
        ],
    },
    DefectRow {
        kind: DefectKind::LabelPoor,
        case: Case::Always,
        what: "a placed label off its best place",
        culprits: "both ends, the relation",
        moves: &[
            fallback(RerouteNear, "routed again, the relation gets a better piece for the label"),
            main(NODE, "the ends too close for a good piece"),
            fallback(RerouteAddRails, "the corridor too narrow for the label"),
            correction(RerouteTrunk, "a fan member's piece before the trunk is too short for its label: the trunk moves over"),
        ],
    },
    DefectRow {
        kind: DefectKind::FanLabelLeaf,
        case: Case::Always,
        what: "the shared label of a fan with a trunk off that trunk: on a branch past the first fork or on a leaf",
        culprits: "the shared node, the fan's relations, the fan",
        moves: &[
            main(RerouteNear, "other lines or labels take the room at the trunk: routed again together"),
            fallback(RerouteAddRails, "a wider corridor at the shared node makes the trunk long enough for the label"),
            fallback(RerouteFanSide, "another side of the shared node gives a longer trunk"),
            fallback(NODE, "the shared node too close to the members for a trunk with a label"),
        ],
    },
    DefectRow {
        kind: DefectKind::Frame,
        case: Case::Always,
        what: "frames too close, sibling frames off line, flow containers of different size or off one line",
        culprits: "the containers and their nodes",
        moves: &[
            main(CONTAINER, "moves a whole container"),
            fallback(CONTAINER_NODE, "one node of a container changes the frame's size"),
        ],
    },
    DefectRow {
        kind: DefectKind::ContainerEmpty,
        case: Case::Always,
        what: "empty slots inside a frame; empty slots of a line without a main relation, a flow item or a fan's shared node, with no container",
        culprits: "the container's nodes; for a sparse line — its nodes",
        moves: &[
            main(NODE, "a node of the container into the empty slot"),
            fallback(Compact, "empty lines across the whole layout"),
        ],
    },
    DefectRow {
        kind: DefectKind::GridOffCentre,
        case: Case::Always,
        what: "the content of a cell of the grid off its centre: the slots of difference between the empty slots on its two sides; up and down the band of a grid of columns, the empty slots above it",
        culprits: "the nodes of the cell on the line nearer to its border; along the band, on the line farther from its place",
        moves: &[
            main(NODE, "a node of the crowded side a slot toward the centre"),
            fallback(Compact, "the empty slots on the far side are an empty line across the layout"),
        ],
    },
    DefectRow {
        kind: DefectKind::FlowGap,
        case: Case::WithContainers,
        what: "a gap between neighbouring flow items, one of them a container",
        culprits: "the items' nodes and containers",
        moves: &[
            fallback(NODE, "a node item next to its neighbour"),
            main(CONTAINER, "moves the container next to its neighbour in the flow"),
            fallback(Compact, "the gap is an empty line"),
        ],
    },
    DefectRow {
        kind: DefectKind::FlowGap,
        case: Case::WithoutContainers,
        what: "a gap between neighbouring flow items, both nodes",
        culprits: "the items' nodes",
        moves: &[
            main(NODE_ALL, "a node next to its neighbour in the flow; the neighbour's slot is taken: trade places"),
            fallback(Compact, "the gap is an empty line"),
        ],
    },
    DefectRow {
        kind: DefectKind::ExcessSpace,
        case: Case::AddedRails,
        what: "area, rows and size above the lower bound of the spec, and added rails, in a layout with added rails",
        culprits: "nodes on the outer lines",
        moves: &[
            main(RerouteDropRails, "takes added rails off a corridor"),
            fallback(Compact, "the rails are needed: removes empty lines, pulls all units towards each side"),
            fallback(NODE, "a node off an outer line empties it"),
        ],
    },
    DefectRow {
        kind: DefectKind::ExcessSpace,
        case: Case::Always,
        what: "area, rows and size above the lower bound of the spec, and added rails",
        culprits: "nodes on the outer lines",
        moves: &[
            main(Compact, "removes empty lines, pulls all units towards each side"),
            fallback(NODE, "a node off an outer line empties it"),
        ],
    },
    DefectRow {
        kind: DefectKind::StickOut,
        case: Case::Always,
        what: "a tall node whose box reaches below the bottoms, or above the tops, of all other nodes: per row beyond them",
        culprits: "the tall node",
        moves: &[
            main(NODE, "the tall node to a slot where other nodes reach its rows"),
            fallback(Compact, "units pulled towards a side bring the other nodes level with the tall node"),
        ],
    },
    DefectRow {
        kind: DefectKind::BandChain,
        case: Case::Always,
        what: "bands of one look enter a node and leave it: by the opposite side at another level band_level and band_level_rail per rail between them, by an adjacent side band_turn, by the same side twice that, times the smaller importance; a fan or a merge its straightest branch",
        culprits: "the node, the far ends of its chain's bands, those bands",
        moves: &[
            main(NODE, "a node of the chain to a slot level with its neighbours in the chain, where one level reaches all three and the chain goes straight through"),
            fallback(RerouteNear, "the chain's bands routed again together: the later one takes the level of the earlier"),
            fallback(RerouteOtherPort, "a band of the chain off its port, to a port level with the other band or on the opposite side"),
            fallback(RerouteChainPorts, "nodes of different heights: their middle ports stand apart, a band takes the port of its side level with the other band"),
        ],
    },
    DefectRow {
        kind: DefectKind::Bundle(BundleSign::Port),
        case: Case::Always,
        what: "relations of a gathered bundle that leave (enter) the shared node by another port than its lines: the sign port each; without lines the bundle's relations but one",
        culprits: "the shared node, the ends of the relations off the port, those relations",
        moves: &[
            main(RerouteFreeSide, "the relation steered to the bundle's side of the node, a relation the other way off it"),
            fallback(RerouteSides, "another side of the node leads the relation into the bundle's port"),
        ],
    },
    DefectRow {
        kind: DefectKind::Bundle(BundleSign::Side),
        case: Case::Always,
        what: "relations of a gathered bundle at its port that enter (leave) their ends from another side than its lines: the sign side each",
        culprits: "the shared node, the ends of the odd relations, those relations",
        moves: &[
            main(RerouteFreeSide, "the relation steered to the bundle's side of its end, a relation the other way off it"),
            fallback(RerouteSides, "another side of the end turns the relation onto the bundle's side"),
        ],
    },
    DefectRow {
        kind: DefectKind::Bundle(BundleSign::Trunk),
        case: Case::Always,
        what: "a gathered bundle whose lines share no trunk: the sign trunk",
        culprits: "the shared node, the ends, the bundle's relations",
        moves: &[main(RerouteNear, "the bundle's lines routed again together find the shared trunk")],
    },
    DefectRow {
        kind: DefectKind::Bundle(BundleSign::Crossing),
        case: Case::Always,
        what: "lines of one gathered bundle cross: the sign crossing each",
        culprits: "the ends, the bundle's relations",
        moves: &[
            main(RerouteNear, "the bundle's lines routed again together go around each other"),
            fallback(MoveUnit(Pick::Culprit, Goals::Trade), "the ends stand in the wrong order: two of them trade places"),
        ],
    },
    DefectRow {
        kind: DefectKind::Bundle(BundleSign::Line),
        case: Case::Always,
        what: "the ends of a gathered bundle off one row or column: the sign line per slot of the smaller span",
        culprits: "the ends, the bundle's relations",
        moves: &[main(END, "an end into the line of the others")],
    },
    DefectRow {
        kind: DefectKind::Bundle(BundleSign::Gap),
        case: Case::Always,
        what: "empty slots among the ends of a gathered bundle in one line: the sign gap each",
        culprits: "the ends, the bundle's relations",
        moves: &[main(END, "an end next to the others")],
    },
    DefectRow {
        kind: DefectKind::Bundle(BundleSign::Facing),
        case: Case::Always,
        what: "the shared node of a gathered bundle along the line of its ends or off their middle: the signs comb and center per slot",
        culprits: "the shared node, the bundle's relations",
        moves: &[main(NODE, "the shared node opposite the middle of the ends' line")],
    },
    DefectRow {
        kind: DefectKind::Any,
        case: Case::Always,
        what: "not a defect: the search's random move",
        culprits: "one random node",
        moves: &[main(NODE, "random move")],
    },
];

/// The row of a defect.
pub fn row_of(graph: &DiagramGraph, genes: &Genes, defect: &Defect) -> &'static DefectRow {
    DEFECTS
        .iter()
        .find(|row| row.kind == defect.kind && row.case.fits(graph, genes, defect))
        .unwrap_or_else(|| panic!("every defect kind has a row: {:?} has none", defect.kind))
}

/// Debugging: `GENETIC_MAIN="label=MoveUnit(Culprit, Slots);fan loose=PlaceFanLine"` names the main move of rows for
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
        None => entry.main,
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

/// The moves of the correction loop for a defect (`search.gene_free_routing`): every routing move of its row the
/// settings keep, in the row's order.
pub fn correction_moves(graph: &DiagramGraph, genes: &Genes, defect: &Defect, settings: &SearchSettings) -> Vec<Mutation> {
    row_of(graph, genes, defect)
        .moves
        .iter()
        // The order is no gene of the loop: every routing takes the one order.
        .filter(|entry| is_routing(entry.mutation) && !matches!(entry.mutation, RerouteOrders))
        .filter(|entry| entry.enabled(settings) && entry.applies(graph, genes, defect))
        .map(|entry| entry.mutation)
        .collect()
}

/// The defects the correction loop answers: those of the search's choice (`search_defects`) with the search's routing
/// moves taken back — every mendable defect with a routing move, the heaviest first.
pub fn correction_defects<'a>(graph: &DiagramGraph, genes: &Genes, score: &'a Score, settings: &SearchSettings) -> Vec<&'a Defect> {
    let mut weighted: Vec<(&Defect, f64)> = score
        .defects
        .iter()
        .filter_map(|defect| {
            let weight = settings.defect_weight(defect.kind.name());
            (weight > 0.0 && defect.mendable && !correction_moves(graph, genes, defect, settings).is_empty())
                .then(|| (defect, defect.penalty * weight))
        })
        .collect();
    weighted.sort_by(|first, second| second.1.total_cmp(&first.1));
    weighted.truncate(settings.defects_considered);
    weighted.into_iter().map(|(defect, _)| defect).collect()
}

/// The index of the move the search takes for a defect among `move_chances`.
pub fn pick_move(moves: &[(Mutation, bool, f64)], random: &mut crate::random::Random) -> usize {
    let chances: Vec<f64> = moves.iter().map(|(_, _, chance)| *chance).collect();
    random.weighted_index(&chances)
}

/// Defects the search chooses from: those with a move, judged mendable by the heuristics, with a non-zero weight; the
/// `defects_considered` heaviest by penalty × kind weight, with these weights for the choice. Equal weights keep the
/// order of the score's defects.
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
            let row = row_of(graph, genes, defect);
            let moves = if settings.gene_free_routing {
                row.moves.iter().any(|entry| entry.searched(settings))
            } else {
                !row.moves.is_empty()
            };
            (weight > 0.0 && defect.mendable && moves)
                .then(|| (defect, defect.penalty * weight))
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
                let main = moves.iter().find(|entry| entry.main);
                serde_json::json!({
                    "kind": row.kind.name(),
                    "case": row.case.name(),
                    "parts": row.parts(),
                    "what": row.what,
                    "culprits": row.culprits,
                    "main": main.map(|entry| format!("{:?}", entry.mutation)),
                    "main_why": main.map(|entry| entry.why),
                    "fallback_chance": row.fallback_chance(settings),
                    "fallbacks": moves.iter().filter(|entry| !entry.main).map(|entry| serde_json::json!({
                        "move": format!("{:?}", entry.mutation),
                        "why": entry.why,
                    })).collect::<Vec<_>>(),
                    "search_order": moves.iter().map(|entry| format!("{:?}", entry.mutation)).collect::<Vec<_>>(),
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
            .find(|entry| entry.main)
            .map_or("no move".to_string(), |entry| format!("{:?}", entry.mutation));
        let fallbacks: Vec<String> = moves
            .iter()
            .filter(|entry| !entry.main)
            .map(|entry| format!("{:?}", entry.mutation))
            .collect();
        out.push_str(&format!(
            "{:42} {:26} {:26} {}\n",
            row.parts().join(", "),
            kind,
            main,
            fallbacks.join(", ")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    /// The table of the terms and the defect table agree: every defect a term names has a row, and every row but the
    /// random move carries some term.
    #[test]
    fn the_term_and_move_tables_agree() {
        for term in Term::ALL {
            assert!(term.defects().iter().all(|kind| DEFECTS.iter().any(|row| row.kind == *kind)), "{}", term.name());
        }
        let settings = Settings::for_tests().search;
        for row in DEFECTS {
            assert!(row.kind == DefectKind::Any || !row.parts().is_empty());
            assert!(
                row.moves.is_empty() || row.moves.iter().filter(|entry| entry.main && entry.enabled(&settings)).count() == 1,
                "{}: one main move",
                row.name()
            );
        }
    }

    #[test]
    fn a_row_override_wins_over_its_kind_and_the_default_chance() {
        let row = DEFECTS.iter().find(|row| row.kind == DefectKind::Fan && row.case == Case::FanLoose).unwrap();
        let mut settings = Settings::for_tests().search;
        settings.fallback_chance = 0.0;
        for (overrides, expected) in [
            (vec![], 0.0),
            (vec![("label", 1.0)], 0.0),
            (vec![("fan", 1.0)], 1.0),
            (vec![("fan", 1.0), ("fan loose", 0.5)], 0.5),
        ] {
            settings.fallback_chances = overrides.into_iter().map(|(name, chance)| (name.to_string(), chance)).collect();
            assert_eq!(row.fallback_chance(&settings), expected);
        }
    }
}
