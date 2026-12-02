//! The correction loop's table: for a defect kind (and case), the corrections the loop lays the routes with, in the
//! order it tries them. A correction keeps the slots and lays relations anew under a restriction. The loop
//! (`correction_moves`, `correction_defects`) reads this table alone; the search's moves of nodes are the defect
//! table's (`defects.rs`), whose rows this one follows.

use crate::genes::Laying;
use crate::graph::DiagramGraph;
use crate::routing::reroutes::Correction;
use crate::score::{BundleSign, Case, Defect, DefectKind, Score};
use crate::settings::SearchSettings;

/// A correction of a defect and why it is there.
pub struct CorrectionEntry {
    pub correction: Correction,
    pub why: &'static str,
}

impl CorrectionEntry {
    /// Whether the settings keep the correction in its row: a move of ports needs more ports a side.
    pub fn enabled(&self, settings: &SearchSettings) -> bool {
        match self.correction {
            RerouteOtherPort => settings.more_ports,
            RerouteChainPorts => settings.more_ports,
            _ => true,
        }
    }
}

const fn correction(correction: Correction, why: &'static str) -> CorrectionEntry {
    CorrectionEntry { correction, why }
}

/// One row: a defect kind (and case) and the corrections the loop tries for it, in order. A kind or case with no row
/// has no correction.
pub struct CorrectionRow {
    pub kind: DefectKind,
    pub case: Case,
    pub corrections: &'static [CorrectionEntry],
}

use Correction::*;

/// The table, in the order of the defect table's rows.
pub static CORRECTIONS: &[CorrectionRow] = &[
    CorrectionRow {
        kind: DefectKind::Unrouted,
        case: Case::Always,
        corrections: &[
            correction(RerouteAddRails, "the corridor is a rail too narrow for the route"),
            correction(RerouteNear, "other lines took the corridor: routed again together"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::ComplexRoute,
        case: Case::Always,
        corrections: &[
            correction(RerouteSides, "the route turns around its own node: another port side"),
            correction(RerouteNear, "other lines force the detour: routed again together"),
            correction(RerouteOtherPort, "another port of the side — a row port of a tall node — removes a bend"),
            correction(RerouteAddRails, "the corridor of the straight route is a rail too narrow: the route goes around"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::GridOutside,
        case: Case::Always,
        corrections: &[
            correction(RerouteNear, "other lines took the room inside the grid: routed again together"),
            correction(RerouteSides, "another port side leads the line inward"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::Step,
        case: Case::Always,
        corrections: &[
            correction(RerouteSides, "ports on facing sides make a step of two bends; another side makes one"),
            correction(RerouteOtherPort, "another port of the side — a row port of a tall node — makes the route straight"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::Crossing,
        case: Case::Always,
        corrections: &[
            correction(RerouteNear, "the lines routed again together go around each other"),
            correction(RerouteOtherPort, "two lines cross by a node: one of them leaves by another port of the side"),
            correction(RerouteSides, "a line of the crossing laid out of or into another side of its node goes around the other line"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::Arrow,
        case: Case::Always,
        corrections: &[
            correction(RerouteSides, "another port side of the relation turns its last segment"),
            correction(RerouteNear, "other lines hold the side: routed again together"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::SharedPort,
        case: Case::Always,
        corrections: &[
            correction(RerouteSidesAny, "one relation of the port can take another port side"),
            correction(RerouteNear, "the port was the only free way: routed again together"),
            correction(RerouteOtherPort, "an entry and an exit part to two ports of the side; an extra port joins the middle one"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::SplitMisaligned,
        case: Case::Always,
        corrections: &[
            correction(RerouteNear, "routed again together, the relations turn off at one point"),
            correction(RerouteSidesAny, "a relation leaves the shared segment by another port side"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::Fan,
        case: Case::FanLoose,
        corrections: &[
            correction(RerouteNear, "no trunk: the fan's lines routed again together"),
            correction(RerouteFanSide, "members entered from different sides"),
            correction(RerouteSidesAny, "a member leaves by a side away from the trunk: another side joins it"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::Label,
        case: Case::Always,
        corrections: &[
            correction(RerouteAddRails, "widens the corridor so the label fits"),
            correction(RerouteNear, "other lines take the room: routed again together"),
            correction(RerouteSides, "another port side gives the relation a longer straight piece"),
            correction(RerouteTrunk, "a fan member's piece before the trunk is too short: the trunk moves over"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::LabelPoor,
        case: Case::Always,
        corrections: &[
            correction(RerouteNear, "routed again, the relation gets a better piece for the label"),
            correction(RerouteAddRails, "the corridor too narrow for the label"),
            correction(RerouteTrunk, "a fan member's piece before the trunk is too short for its label: the trunk moves over"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::FanLabelLeaf,
        case: Case::Always,
        corrections: &[
            correction(RerouteNear, "other lines or labels take the room at the trunk: routed again together"),
            correction(RerouteAddRails, "a wider corridor at the shared node makes the trunk long enough for the label"),
            correction(RerouteFanSide, "another side of the shared node gives a longer trunk"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::ExcessSpace,
        case: Case::AddedRails,
        corrections: &[
            correction(RerouteDropRails, "takes added rails off a corridor"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::BandChain,
        case: Case::Always,
        corrections: &[
            correction(RerouteNear, "the chain's bands routed again together: the later one takes the level of the earlier"),
            correction(RerouteOtherPort, "a band of the chain off its port, to a port level with the other band or on the opposite side"),
            correction(RerouteChainPorts, "nodes of different heights: their middle ports stand apart, a band takes the port of its side level with the other band"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::Bundle(BundleSign::Port),
        case: Case::Always,
        corrections: &[
            correction(RerouteFreeSide, "the relation steered to the bundle's side of the node, a relation the other way off it"),
            correction(RerouteSides, "another side of the node leads the relation into the bundle's port"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::Bundle(BundleSign::Side),
        case: Case::Always,
        corrections: &[
            correction(RerouteFreeSide, "the relation steered to the bundle's side of its end, a relation the other way off it"),
            correction(RerouteSides, "another side of the end turns the relation onto the bundle's side"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::Bundle(BundleSign::Trunk),
        case: Case::Always,
        corrections: &[
            correction(RerouteNear, "the bundle's lines routed again together find the shared trunk"),
        ],
    },
    CorrectionRow {
        kind: DefectKind::Bundle(BundleSign::Crossing),
        case: Case::Always,
        corrections: &[
            correction(RerouteNear, "the bundle's lines routed again together go around each other"),
        ],
    },
];

/// The corrections of a defect's row: none when its kind and case have no row.
pub fn corrections_of(graph: &DiagramGraph, genes: &Laying, defect: &Defect) -> &'static [CorrectionEntry] {
    CORRECTIONS
        .iter()
        .find(|row| row.kind == defect.kind && row.case.fits(graph, genes, defect))
        .map_or(&[], |row| row.corrections)
}

/// The moves of the correction loop for a defect: every correction of its row the settings keep, in the row's order.
pub fn correction_moves(graph: &DiagramGraph, genes: &Laying, defect: &Defect, settings: &SearchSettings) -> Vec<Correction> {
    corrections_of(graph, genes, defect)
        .iter()
        .filter(|entry| entry.enabled(settings))
        .map(|entry| entry.correction)
        .collect()
}

/// The defects the correction loop answers: every mendable defect with a correction, the heaviest first.
pub fn correction_defects<'a>(graph: &DiagramGraph, genes: &Laying, score: &'a Score, settings: &SearchSettings) -> Vec<&'a Defect> {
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
