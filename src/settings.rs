//! Engine settings: the built-in `assets/model.toml` and an optional caller file on top of it.
//! The caller file sets only changed keys: tables merge by key.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

const DEFAULT_SETTINGS_TOML: &str = include_str!("../assets/model.toml");

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub search: SearchSettings,
    pub placement: PlacementSettings,
    pub quick: QuickSettings,
    pub score: ScoreSettings,
    pub routing: RoutingSettings,
    pub labels: LabelSettings,
    pub sizes: SizeSettings,
    pub compaction: CompactionSettings,
    pub render: RenderSettings,
    pub tags: TagSettings,
    pub sequence: SequenceSettings,
    pub gantt: GanttSettings,
    pub grid: GridSettings,
    /// What the project folders give a drawing: not a key of the model, found beside the picture and the spec.
    #[serde(skip)]
    pub project: crate::project::Project,
    /// The picture also carries a draw.io diagram: not a key of the model.
    #[serde(skip)]
    pub drawio: bool,
    /// The types of the engine, the project and the caller's file, before the spec's: not a key of the model. The
    /// cascade lays the spec's types over them and resolves every element.
    #[serde(skip)]
    pub book: crate::cascade::Book,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchSettings {
    pub stop_by: StopBy,
    pub cpu_budget_seconds: f64,
    pub wall_budget_seconds: f64,
    pub max_evaluations: usize,
    pub count_evaluations: usize,
    pub emergency_cpu_seconds: f64,
    pub stop_after_stagnant_generations: usize,
    /// Stop after this many generations in which the best score of the search did not improve, whatever the lineages
    /// behind it do; 0 — never.
    pub stop_after_best_stagnant_generations: usize,
    /// In every laying of a placement: the rounds of the correction loop at most; 0 — no loop.
    #[serde(default)]
    pub correction_depth: usize,
    /// The rails the correction `reroute trunk` moves a fan tree's trunk over, at most.
    #[serde(default)]
    pub trunk_offset_max: i32,
    pub random_seed: u32,
    pub threads: usize,
    pub initial_population: usize,
    /// The layouts of the quick mode after its descent seed the search, each with a lineage, in place of as many random
    /// initial layouts.
    pub quick_seeds: bool,
    pub children_per_generation: usize,
    pub lineages: usize,
    pub members_per_lineage: usize,
    pub lineage_grace_generations: usize,
    /// The generation at which the best member's band chains, folded in line at each turn, start a lineage of their own
    /// (`mutations::fold_children`); 0 — never.
    pub fold_generation: usize,
    pub improvement_window_generations: usize,
    pub min_improvement_share: f64,
    pub leaders: usize,
    pub twin_grace_generations: usize,
    pub defects_considered: usize,
    pub defects_per_parent: usize,
    pub max_variants_per_operator: usize,
    pub random_move_chance: f64,
    pub random_swap_containers_chance: f64,
    pub random_flow_kind_chance: f64,
    pub fan_spine_clearance: i32,
    pub max_rerouted_edges: usize,
    pub max_reroute_candidates: usize,
    pub inserted_rails: [i32; 2],
    pub max_extra_rails: i32,
    pub finalists: usize,
    pub chain_depth: usize,
    pub chain_beam: usize,
    pub chain_leaders: usize,
    pub compact_chain_depth: usize,
    pub random_compact_chance: f64,
    /// After the search and its swaps: rounds of `reroute chain-ports` on the winner — a band of a chain off one level
    /// at a node takes the port of its side level with the other band; 0 — none.
    #[serde(default)]
    pub final_chain_ports: usize,
    /// After the search: rounds of `reroute swap-ports` on the winner — every two lines of one side that run together
    /// and meet, a child each; the best child that lowers the score is the new winner and the next round starts from
    /// it. 0 — no such pass.
    pub final_swap_ports: usize,
    /// The layouts the chains evaluated, kept by their layings so that a chain meeting one again takes it from there:
    /// at most this many, the cache emptied when full. 0 — a chain evaluates every layout it meets.
    pub chain_cache_size: usize,
    /// The chains of a generation in lockstep: before them the main random sequence gives each leader a seed of its
    /// own, in the leaders' order; the steps of one depth of every chain are evaluated as one batch. False — the chains
    /// one after another on the main random sequence, a batch for every step.
    pub chain_lockstep: bool,
    /// This share of the initial layouts is built by the quick placement with its forks drawn at random — its variant,
    /// cycles in story order or not, the weight of a chain's row, noise in the sweeps of the rows. 0 — none.
    pub quick_drawn_share: f64,
    /// During the search a fan tree is laid in the one shape its laying keeps; without one, or when it does not fit, a
    /// few shapes are measured — the side facing its ends and any side, both ways each, the lines one by one —
    /// (`routing.first_tree_shape`). False — every shape is laid and measured in every evaluation, as in the picture
    /// drawn.
    pub one_tree_shape: bool,
    /// With `one_tree_shape`: a fan tree, not loose, whose laying keeps no shape that fits has its shapes measured in the
    /// order that lays the cheapest first most often — its first side nearest end first, any side both ways, its first
    /// side farthest end first, the lines one by one — until this many fit (`routing.tree_shapes_measured`); not in
    /// the quick mode. 0 — the few shapes all measured, in the order of the sides.
    pub tree_shapes_measured: usize,
    /// After the search, rounds on the winner in which every other shape of every fan tree gives a child; the
    /// cheapest below the winner's score becomes the winner. 0 — none.
    pub final_tree_shapes: usize,
    /// After the search, before the swaps of ports: rounds of `refold` on the winner — every new shape of the content
    /// of every frame, a child each; the best child that lowers the score is the new winner and the next round starts
    /// from it. 0 — no such pass.
    #[serde(default)]
    pub final_refold_cells: usize,
    /// After the search and after quick, last: rounds of the obvious moves of compactness on the winner
    /// (`mutations::compaction_children`); the best child that lowers the score is the new winner and the next round
    /// starts from it. 0 — no such pass.
    pub final_compactions: usize,
    /// The obvious moves of the flow on the winner after the compactions (`mutations::flow_children`), at most this
    /// many, join the picture's candidates, laid afresh; 0 — none.
    pub final_flow_moves: usize,
    /// The price of a container lower than a sibling beside it, judged only between the picture's chosen placement and
    /// the lifts of its lower containers (`mutations::lift_children`); the score keeps none. 0 — no lifts.
    pub final_frame_top: f64,
    /// The final passes' best children no better than their round's winner by the search's estimate, this many, join
    /// the picture's candidates, laid afresh like the winner's. 0 — none.
    pub final_candidates: usize,
    /// The compaction pass: the nodes of a zone of the author's grid move within every slot of the bands it spans, out
    /// to the frames of the bands beside it; false — within the rectangle of the zone's nodes.
    pub compaction_zone_room: bool,
    /// The compaction pass: an outermost row or column of a region is sparse when less than this share of its slots is
    /// taken.
    pub compaction_sparse_share: f64,
    /// The compaction pass: a lone node's new place lies within this many slots of one of its neighbours.
    pub compaction_near_slots: i32,
    /// The compaction pass packs holes: an outer line of a container is pulled whatever its share, and a pulled node
    /// with no relations may take any free place of its own region, the nearest first; false — only sparse lines, and
    /// a node with no neighbour to land near is never pulled.
    pub compaction_pack_holes: bool,
    /// The compaction pass takes a child as cheap as its winner, within the rounding, when no child is cheaper and the
    /// child shrinks the picture's extent — its rows that hold a box and its columns —; false — only a cheaper child.
    pub compaction_tie_shrinks: bool,
    /// The compaction pass slides a container's whole content up to `compaction_slide_slots` slots up or left into
    /// free cells of its parent's room; false — containers move only with the search.
    pub compaction_container_slide: bool,
    /// The compaction pass: a node slides into a gap of at most this many slots.
    pub compaction_slide_slots: i32,
    /// The compaction pass: a node of more relations than this does not slide — its place is the search's.
    pub compaction_slide_links: usize,
    /// Weight of each defect kind in the search's choice of a defect to fix, by kind name; a missing kind weighs 1,
    /// weight 0 leaves the kind out of the choice.
    #[serde(default)]
    pub defect_weights: BTreeMap<String, f64>,
    /// The search answers a defect with the main move of its row of the `DEFECTS` table; this is the chance that it
    /// takes one of the row's fallbacks instead.
    pub fallback_chance: f64,
    /// `fallback_chance` of single rows, by the row's name — a defect kind or a kind with its case,
    /// `fan loose`. The case name wins over the kind name.
    pub fallback_chances: BTreeMap<String, f64>,
    /// A side has more ports than its middle one (`routing.ports_per_side` above 1): the move `reroute other-port`
    /// answers defects. Copied from the routing settings when the settings are loaded.
    #[serde(skip)]
    pub more_ports: bool,
}

/// What stops the search besides stagnation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StopBy {
    /// An evaluation count: the result depends on the spec, the settings and the seed alone. A time limit stops only
    /// a runaway search, and says so.
    Count,
    /// The time budgets, CPU and wall-clock, or an evaluation count: the number of generations, and so the result,
    /// depends on the machine's speed and load.
    Time,
}

impl SearchSettings {
    /// Weight of a defect kind in the search's choice.
    pub fn defect_weight(&self, kind: &str) -> f64 {
        self.defect_weights.get(kind).copied().unwrap_or(1.0)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacementSettings {
    pub sparse_chance: [f64; 2],
    pub fan_row_chance: f64,
    pub fan_row_max: usize,
    pub order_noise: f64,
    pub keep_random_order_chance: f64,
    pub sink_bias: f64,
    pub fan_below_chance: f64,
    pub temporary_fan_chance: f64,
    pub main_path_chance: f64,
    /// Share of random placements whose cycles run in the order of their story (`story_back_edges`); above 0 a cycle
    /// through an item of a flow is laid so too, in quick's placements as well. 0 — the layers before it.
    pub story_cycle_share: f64,
    pub uniform_frames_chance: f64,
}

/// The quick mode (`draw --quick`): one placement built by rules, no search.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuickSettings {
    /// Sweeps of neighbour barycentres after the order of the spec.
    pub order_sweeps: usize,
    /// A group aims at the width √(width_per_slot × its slots), in slots.
    pub width_per_slot: f64,
    /// The narrowest width a group is folded to.
    pub min_width: i32,
    /// Every other band of a folded group runs right to left.
    pub snake: bool,
    /// The variants of the placement fold a group into at most 1, 2, … this many bands.
    pub max_bands: usize,
    /// One more variant fills every band up to the width of its group.
    pub filled_bands: bool,
    /// How many of the cheapest variants the descent carries down.
    pub descended_variants: usize,
    /// How many of the best children of the first round of each descent are carried down; the cheapest end wins. 1 —
    /// the best alone.
    pub first_beam: usize,
    /// The pull of a band on the order of a column and on the row of its ends, against 1 of a line.
    pub band_weight: f64,
    /// The pull of a main relation, where the diagram has main relations, against 1 of a secondary one.
    pub main_weight: f64,
    /// A cycle runs step by step in the order of its story, the relation that closes it left out of the layers; off —
    /// a cycle stands in one layer.
    pub story_cycles: bool,
    /// In the last sweep a unit with one neighbour in an earlier layer weighs it this many times more in the row it
    /// stands at; 1 — as every neighbour.
    pub chain_weight: f64,
    /// Rounds of the targeted descent after the placement; 0 — none.
    pub descent_rounds: usize,
    /// The children of a round, and the variants of the placement, scored in full: the cheapest by the rough score;
    /// 0 — every one, no rough score.
    pub rough_finalists: usize,
    /// Rounds that score every child in full after a descent in the order of the rough score.
    pub full_rounds: usize,
    /// With the rough score, the main moves of this many heaviest defects lead every round.
    pub leading_defects: usize,
    /// The descent moves every culprit node of a defect in turn after the round's own children; off — the one drawn.
    pub every_target: bool,
    /// With the rough score, the most children that move a node — the cheapest by the rough score — and the most that
    /// keep the slots a round of the descent or of the refolds scores in full, beside its leading ones; 0 — all.
    pub round_cap: usize,
    /// The most children that move a node — the cheapest by the rough score — and the most that keep the slots a full
    /// round after the descent scores; 0 — all of them.
    pub full_cap: usize,
    /// A start placement of a variant the descent carried down, whose rough score is no worse than its end's, is laid
    /// and judged with the ends: the estimate of its routes alone may have made the descent leave it.
    pub laid_starts: bool,
    /// The quick mode is on: not a key of the model, `draw --quick` sets it.
    #[serde(skip)]
    pub on: bool,
}

impl QuickSettings {
    /// The children a round scores in full at once: `rough_finalists`, or all of them without the rough score.
    pub fn rough_batch(&self) -> usize {
        if self.rough_finalists > 0 { self.rough_finalists } else { usize::MAX }
    }

    /// The most children a round in the order of the rough score scores: `round_cap`, or all of them.
    pub fn round_limit(&self) -> usize {
        if self.round_cap > 0 { self.round_cap } else { usize::MAX }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScoreSettings {
    pub primary_multiplier: f64,
    pub secondary_multiplier: f64,
    /// A band — a relation whose type sets `band` — pays its bends this many times a line of its importance.
    pub band_bend_factor: f64,
    /// A band pays its length and detour this many times a line of its importance.
    pub band_length_factor: f64,
    pub bend_progression: f64,
    pub soft_bends: usize,
    pub detour_allowance: f64,
    pub secondary_flow_factor: f64,
    pub secondary_against_flow: f64,
    pub scc_direction_factor: f64,
    pub fan_trunk_ratio: f64,
    pub frame_min_gap: f64,
    /// A diagonal end of a node joins the side more of its other ends lie straight beyond, the ends of its explicit
    /// fans counted too; false — the other ends of no fan.
    pub bundle_fan_ends: bool,
    /// A line the port plan moves onto another side of its node is read by that side: its bundle, the router's mates,
    /// the moves that avoid its side; false — by the side the routing laid.
    pub moved_sides: bool,
    pub costs: ScoreCosts,
}

/// The relaxed tiers of a label: 1 — clear in the hover of both ends of the relation, 2 — of one, 3 — of neither.
pub const RELAXED_TIERS: usize = 3;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScoreCosts {
    pub unrouted: f64,
    /// A band no corridor holds whole, routed as a line; 0 — such a band stays unrouted.
    #[serde(default)]
    pub band_narrow: f64,
    pub length: f64,
    pub bend: f64,
    pub too_many_bends: f64,
    pub detour: f64,
    pub crossing: f64,
    pub corridor_rails: f64,
    pub junction: f64,
    pub reverse: f64,
    pub same_column: f64,
    pub upward: f64,
    pub rising: f64,
    pub falling: f64,
    pub arrow_left: f64,
    pub arrow_up: f64,
    pub arrow_down: f64,
    pub fork_misaligned: f64,
    pub mixed_port: f64,
    pub parallel_shared_port: f64,
    /// Each open port of a side beyond its middle one; 0 — free.
    pub extra_port: f64,
    /// A fan the genes split.
    pub fan_split: f64,
    /// The signs of a bundle, each priced for a bundle the routes gathered and for an explicit fan.
    pub signs: SignPrices,
    pub label: f64,
    pub label_missing: f64,
    /// A label a relaxed tier placed, per label, by tier: below `label_missing`.
    pub label_relaxed: [f64; RELAXED_TIERS],
    /// A fan's shared label off the trunk of the fan, per label; 0 — free, and the label takes its best piece.
    pub fan_label_off_trunk: f64,
    pub frame_crossing: f64,
    /// A relation's line outside the outer rectangle of the author's grid, per rail, weighted by importance; 0 — free.
    /// A diagram without a grid has no such term.
    pub grid_outside: f64,
    /// The content of a cell of the author's grid off its centre, per slot of difference between the empty slots on its
    /// two sides; 0 — free. A diagram without a grid has no such term.
    pub grid_off_centre: f64,
    /// The content of a cell of a grid of columns off its place up and down its band — `grid_along_anchor` —, per
    /// slot; 0 — free. A grid of rows pays nothing: the flow along a lane sets the place.
    pub grid_along: f64,
    pub container_empty: f64,
    pub sparse_line: f64,
    pub sparse_line_free: f64,
    pub frame_align: f64,
    pub flow_size: f64,
    pub flow_line: f64,
    pub flow_gap: f64,
    pub area: f64,
    pub per_row: f64,
    pub expansion: f64,
    /// A node of several slots, per row it sticks out below or above every other node; 0 — free.
    pub stick_out: f64,
    /// A band chain off one level: two bands of one look that enter and leave opposite sides of a node at different
    /// levels, per such pair, times the smaller importance of the two; 0 — free.
    pub band_level: f64,
    /// The same pair, per rail between the two levels, on top of `band_level`.
    pub band_level_rail: f64,
    /// A band chain that turns through a node: the two bands enter and leave by adjacent sides — twice by one side —,
    /// times the smaller importance of the two; 0 — free.
    pub band_turn: f64,
    pub columns: SizeCosts,
    pub rows: SizeCosts,
}

impl ScoreCosts {
    /// The price of a band chain through a node, before importance: it enters by side `entry` and leaves by side `exit`
    /// (`slots::Side`), its two ports `rails` apart along the sides. Through opposite sides it pays for
    /// the levels, nothing on one level; through adjacent sides one turn, through one side two.
    pub fn band_chain_price(&self, entry: usize, exit: usize, rails: i32) -> f64 {
        if exit == crate::slots::OPPOSITE_SIDE[entry] {
            if rails == 0 { 0.0 } else { self.band_level + self.band_level_rail * rails.abs() as f64 }
        } else if exit == entry {
            2.0 * self.band_turn
        } else {
            self.band_turn
        }
    }

    /// Whether a band chain through a node is priced: off one level or turning.
    pub fn prices_band_chain(&self) -> bool {
        self.band_level > 0.0 || self.band_level_rail > 0.0 || self.band_turn > 0.0
    }

    /// Whether any sign of a bundle is priced: without it the score prices no bundle.
    pub fn prices_bundles(&self) -> bool {
        let signs = &self.signs;
        [signs.port.gathered, signs.port.explicit, signs.side, signs.trunk, signs.crossing, signs.line, signs.gap, signs.comb, signs.center.gathered, signs.center.explicit, signs.shape]
            .iter()
            .any(|&price| price > 0.0)
    }

    /// Whether a relation outside the lines of its bundle is priced: the signs "port" and "side".
    pub fn prices_out(&self) -> bool {
        self.signs.port.gathered > 0.0 || self.signs.port.explicit > 0.0 || self.signs.side > 0.0
    }
}

/// The price of a sign that an explicit fan pays otherwise than a gathered bundle: a cell of the table.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignPrice {
    /// For a bundle the routes gathered.
    pub gathered: f64,
    /// For an explicit fan: a bundle the author asked for by `fan`.
    pub explicit: f64,
}

impl SignPrice {
    pub fn of(self, explicit: bool) -> f64 {
        if explicit { self.explicit } else { self.gathered }
    }
}

/// The prices of the signs of a bundle, `[score.costs.signs]`: one price per sign, for a gathered bundle and an
/// explicit fan alike, and the cells where an explicit fan costs otherwise. How each sign is measured —
/// `docs/algorithm.md`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignPrices {
    /// One port of the shared node, per relation off it.
    pub port: SignPrice,
    /// One side of the ends, per relation off it.
    pub side: f64,
    /// One trunk.
    pub trunk: f64,
    /// No crossing among its lines, per crossing.
    pub crossing: f64,
    /// The ends in one row or column, per slot off it.
    pub line: f64,
    /// The ends side by side, per empty slot among them.
    pub gap: f64,
    /// The shared node opposite the line of the ends, per slot along it.
    pub comb: f64,
    /// The shared node opposite the middle of the ends, per slot off it.
    pub center: SignPrice,
    /// The shape of a fan — one port, one side, one trunk, one line, the shared node opposite it: an explicit fan off
    /// it, once.
    pub shape: f64,
}

/// The price book: the unit prices the score, the router, the hub search and the rail placement read alike.
impl ScoreSettings {
    /// The importance of a relation: `primary_multiplier` for a main one, `secondary_multiplier` else.
    pub fn importance(&self, graph: &crate::graph::DiagramGraph, edge: usize) -> f64 {
        if graph.edges[edge].primary { self.primary_multiplier } else { self.secondary_multiplier }
    }

    /// What a relation's bends cost on top of its importance: `band_bend_factor` for a band — the relation whose type
    /// sets `band`, also when it is routed as a line —, 1 for a line.
    pub fn bend_factor(&self, graph: &crate::graph::DiagramGraph, edge: usize) -> f64 {
        if graph.band(edge).is_some() { self.band_bend_factor } else { 1.0 }
    }

    /// The same for its length: `band_length_factor` for a band.
    pub fn length_factor(&self, graph: &crate::graph::DiagramGraph, edge: usize) -> f64 {
        if graph.band(edge).is_some() { self.band_length_factor } else { 1.0 }
    }

    /// The price of a line's bend after `made` bends, before the factors: it grows by `bend_progression`.
    pub fn bend(&self, made: usize) -> f64 {
        self.costs.bend * (1.0 + made as f64 * self.bend_progression)
    }

    /// The same with `too_many_bends` for a bend beyond `soft_bends`: what a route pays for a turn as it is laid.
    pub fn turn(&self, made: usize) -> f64 {
        let bend = self.bend(made);
        if made + 1 > self.soft_bends { bend + self.costs.too_many_bends } else { bend }
    }

    /// The price of an arrow pointing `arrow`, before importance, against where its target stands, `toward` — both in
    /// the frame of the relation: none when the arrow agrees, pointing toward the target along either axis.
    pub fn arrow(&self, arrow: (i32, i32), toward: (f64, f64)) -> f64 {
        let ((x, y), (along_x, along_y)) = (arrow, toward);
        let near = crate::score::ROUNDING;
        let agrees = (x > 0 && along_x > near) || (y > 0 && along_y > near) || (x < 0 && along_x < -near) || (y < 0 && along_y < -near);
        if agrees {
            return 0.0;
        }
        let costs = &self.costs;
        (if x < 0 { costs.arrow_left } else { 0.0 }) + (if y < 0 { costs.arrow_up } else { 0.0 }) + (if y > 0 { costs.arrow_down } else { 0.0 })
    }
}

/// Progressive penalty on the number of columns or rows: free up to comfort, soft × n² up to limit, hard × n² beyond.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SizeCosts {
    pub comfort: f64,
    pub limit: f64,
    pub soft: f64,
    pub hard: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoutingSettings {
    pub hub_paths: usize,
    /// A loose fan routed as one tree: a step along the tree's own segments costs this share of a step elsewhere.
    pub fan_tree_step: f64,
    /// A hub path pays `frame_crossing` times this for each step into or out of a frame band it need not cross.
    pub hub_frame_factor: f64,
    /// Open ports on a side of a node: the middle and `(ports_per_side - 1) / 2` pairs about it, and the rows of a
    /// tall node on its left and right; 1 — the middle one only.
    pub ports_per_side: usize,
    /// Distance between neighbouring ports of a side, in rails, with `ports_per_side` above 1.
    pub port_spacing_rails: i32,
    /// A tall node with a band chain through it may grow by up to this many rails, within the rows it covers, when
    /// that gives the chain a common level at it; 0 — no growth.
    pub band_chain_growth: i32,
    /// Bands are routed in one pass, like lines: before every line, the bands of fan blocks first; a band that finds
    /// no way is routed as a line in the same pass and pays `band_narrow`, and asks for no rails on demand. False — a
    /// lost band has everything routed again, bands first, then as a line, and its corridors widened on demand.
    pub bands_in_one_pass: bool,
    /// A member of an implicit bundle — a declared fan's member at its far end too — joins it only where its own best
    /// free route is not straight and the bundle's costs it at most this many bends more and no crossing more;
    /// else it goes alone, on its own best sides.
    pub bundle_extra_bends: usize,
    /// Above 0: a relation that finds no room adds a rail to each corridor where it got stuck — between its ends when
    /// it found no hub path —, and the routing goes on in the same evaluation, every relation laid already kept on its
    /// hub path, up to this many times; rails on demand then widen no corridor for it. A fan block that finds no
    /// routing as a block has its relations routed one by one. 0 — they stay unrouted, and rails on demand widen their
    /// corridors in further passes.
    pub line_rails_rounds: usize,
    /// Rails on demand widen a layout without routing it afresh: the widened layout lays the relations on their hub
    /// paths of the evaluation it widens, and routes anew only those that lost their label. False — every relation is
    /// routed afresh.
    pub relay_rails_on_demand: bool,
    /// The rounds of rails on demand an evaluation takes; 0 — until a round gains nothing, so the evaluation of genes
    /// that hold the rails it chose widens no further and scores the same: the score is a function of the genes.
    pub rails_on_demand_rounds: usize,
    /// The routings with the split at the source an evaluation takes (`evaluation::evaluate_split`); 0 — until the
    /// labels of the layout kept ask for no relation more, so a child with its parent's set scores as its parent.
    pub split_rounds: usize,
    /// The routing lays the lanes of a multiport as the picture draws them and keeps their room: a route is laid only
    /// where the lanes of its ports find their room free, and no line of another port runs along that room or turns
    /// in it; the picture takes the lanes as laid, and the labels stand beside them. False — the picture lays the
    /// lanes after the routing, the labels moved after them.
    pub lane_room: bool,
    /// The ends on every side of a node are placed after the routing and before the score (`port_plan.rs`): a line
    /// that bends more than the obvious route between its nodes takes it where it is free; the ends at one port that
    /// run on together one bundle, the bundles in the order of where their lines go, evenly along the side, a straight
    /// line moved whole, lines joining one trunk from facing sides level. False — the routing's ports as they are, the
    /// scores before it.
    pub port_plan: bool,
    /// A port whose end would touch the end of another relation on its side — their heads or bands and the gap
    /// between them (`render.multiport_gap`) — is closed to the routing, and the port plan keeps the ends of a side so
    /// far apart: no two ends at a side touch. False — the ends as near as the ports stand, the scores before it.
    pub head_room: bool,
    /// The least rails between the point where the trunk of a fan block meets its spine and the level of a branch, the
    /// branch's own level excepted: nearer, the branch beyond the meeting would jog to the trunk. At least
    /// `sizes.min_run_rails`, the value that gives the scores before it.
    pub trunk_meeting_rails: i32,
    /// The picture's port plan parts a labelled line that runs on one track with another relation's line out of one
    /// port onto a port of its own, where no straight piece of its own holds its label, and its full test refuses a move
    /// that brings a line onto another relation's track (`port_plan::settle`). False — the tracks as the routing shares
    /// them, the pictures before it.
    pub part_shared_tracks: bool,
    /// The side rule of the picture's port plan (`port_plan::simpler_route`) lays an end of a band only where its
    /// reach stands within the corners of the side, as the plan's own places keep it (`Bundle::within`): a band's end
    /// by a corner would be moved onto the straight part of the side in the picture, shortening the piece before it
    /// below its corner. False — a rail within the corners whatever the end, the pictures before it.
    pub side_rule_band_reach: bool,
    /// Not a key: the port plan in the search's form — the places of the ends without the routes laid anew between
    /// new ports and without the last step (`port_plan::plan_ports`); the search evaluates so, the picture with the whole
    /// plan (`Settings::for_search`).
    #[serde(skip)]
    pub search_port_plan: bool,
    /// The laying of a placement chooses among its routings by the score less this
    /// much for every band that runs straight, and the port plan's last step lets a band of an implicit bundle take a
    /// straight line free between its nodes, fitted by its drawn half-width. 0 — neither, the pictures before it.
    #[serde(default)]
    pub straight_band_bonus: f64,
    /// Not a key: a fan tree is laid in its laying's shape, or the cheapest of a few, not the cheapest of all — the
    /// search evaluates so with `search.one_tree_shape` (`Settings::for_search`).
    #[serde(skip)]
    pub first_tree_shape: bool,
    /// Not a key: how many shapes of a tree that fit the search measures in its fixed order, 0 — all of the few — the
    /// search evaluates so with `search.tree_shapes_measured` (`Settings::for_search`).
    #[serde(skip)]
    pub tree_shapes_measured: usize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelSettings {
    pub shared_port_zone: f64,
    pub ambiguity_distance: f64,
    /// As the picture and `genetic check` read a label (`labels::LabelRoom::along`): a line of another relation that
    /// runs beside more of it than its own line reads as its line while nearer than its own line and this, rails.
    pub read_along_distance: f64,
    pub max_candidates: usize,
    pub min_run_for_label: f64,
    pub end_inset: f64,
    pub long_run: f64,
    pub label_gap: f64,
    /// A label takes a place clear of the lines of other relations before any other: with none at the three places
    /// of its pieces it slides along them; an ambiguous place only when no clear one is left, and in the relaxed tiers
    /// a place a line runs through only when no other is. False — the three places, ambiguity priced alone, the
    /// scores before it.
    pub clear_first: bool,
    /// The step a label slides by along its line in the picture's last pass and in `genetic check`, rails: the half
    /// rail of the grid; the picture is not bound to the rails, and a finer step finds narrower places. No score
    /// reads it.
    pub picture_slide: f64,
    /// A label with no clean place in the picture's last pass takes the place that falls least short of one by the
    /// relaxed rules (`labels::LabelRoom::best_place`); false — it stays where it stands. `genetic check` judges by
    /// the rule either way. No score reads it.
    pub picture_relaxed: bool,
    /// A label with no clean place in its own wrap in the picture's last pass tries the other wraps of its text
    /// (`pixel_labels::best_wrapped_place`); false — it keeps its wrap. `genetic check` judges by the rule either way. No
    /// score reads it.
    pub picture_wraps: bool,
    /// The other wraps of a label (`pixel_labels::label_wraps`) that leave a word of this many letters or fewer alone on a
    /// line among others are tried last: taken only when no other wrap gives a clean place. 0 — every wrap in its
    /// order, the pictures before it. `genetic check` judges by the same. No score reads it.
    pub lone_word_letters: usize,
    /// Not a key: the strict tier alone, no relaxed place for a label that finds none — the search evaluates so
    /// (`Settings::for_search`); the picture drawn takes the relaxed tiers.
    #[serde(skip)]
    pub strict_only: bool,
    pub costs: LabelCosts,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelCosts {
    pub ambiguity: f64,
    pub horizontal: f64,
    pub vertical: f64,
    pub center: f64,
    pub source: f64,
    pub target: f64,
    pub below: f64,
    pub overhang_per_rail: f64,
    pub length_bonus: f64,
    pub extra_line: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SizeSettings {
    pub rail_pixels: f64,
    pub node_height_pixels: f64,
    pub node_width_min_pixels: f64,
    pub node_width_max_pixels: f64,
    /// The widest common width of a diagram in which a node has a table, children or tags.
    pub node_width_max_table_pixels: f64,
    /// Room between two blocks of a node's content, pixels.
    pub content_gap_pixels: f64,
    /// Room under the last block of a node's content, pixels.
    pub content_bottom_pixels: f64,
    /// The side of the square a figure is drawn in, in the middle of its slot, pixels: a shape with its text beside it.
    pub figure_size_pixels: f64,
    /// The children of a node, pixels: the font of a child's name and of its description, the step from the name's
    /// baseline to the description's, the room above and below the text inside a frame and left and right of it,
    /// the gap between two frames, the side of the type mark and of the brand icon and the gap after them, the legs
    /// of the cut corner of a child.
    pub child_name_font_pixels: f64,
    pub child_description_font_pixels: f64,
    pub child_line_step_pixels: f64,
    pub child_padding_pixels: f64,
    pub child_inset_pixels: f64,
    pub child_gap_pixels: f64,
    pub child_mark_pixels: f64,
    pub child_mark_gap_pixels: f64,
    pub child_corner_pixels: f64,
    /// The slot of an architecture diagram grows when at least this share of its nodes need more than one slot and
    /// no more than the grown one; a value above 1 never grows it.
    pub slot_growth_share: f64,
    /// The largest growth of the slot, in steps of two rails: 0 — the slot never grows.
    pub slot_growth_steps_max: i32,
    pub column_gap_rails: i32,
    pub row_gap_rails: i32,
    pub margin_rails: i32,
    pub route_clearance_rails: i32,
    pub frame_gap_rails: f64,
    pub frame_clearance_pixels: f64,
    pub port_straight_rails: i32,
    pub min_run_rails: i32,
    pub frame_pad_step_pixels: f64,
    pub frame_pad_variants_pixels: Vec<f64>,
    pub label_clearance_pixels: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompactionSettings {
    pub min_gap_rails: i32,
    pub label_inset_rails: f64,
    pub arrow_rails: f64,
    pub label_gap_rails: f64,
    /// A label whose piece leaves no place clear of nodes and other labels holds where it stood, its rails kept, and the
    /// layout is compacted again. False — it takes a place clear of nodes alone, the pictures before it.
    pub label_holds_off_labels: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderSettings {
    pub canvas_margin_pixels: f64,
    pub legend_gap_pixels: f64,
    pub legend_title: String,
    /// Between two marks of one item of the legend — swatches, samples and plates that share a caption — pixels.
    pub legend_group_gap_pixels: f64,
    /// The credit in the bottom-right corner of every picture: its text, the title of the link — empty, no credit —, the
    /// address it links to — empty, no link —, the size of its signature, the units of the signature's path to the em
    /// and the pen along its outline, the mark before it — width and height —, the room between them and the width of
    /// the lines of the mark; the least room between it and the legend on the legend's last row, and the line of its
    /// own it takes otherwise, from the bottom of what stands above to its baseline. Pixels.
    pub credit_text: String,
    pub credit_link: String,
    pub credit_signature_pixels: f64,
    pub credit_signature_em: f64,
    pub credit_signature_stroke_pixels: f64,
    pub credit_mark_pixels: [f64; 2],
    pub credit_mark_gap_pixels: f64,
    pub credit_mark_stroke_pixels: f64,
    pub credit_gap_pixels: f64,
    pub credit_line_pixels: f64,
    pub label_overlap_margin_pixels: f64,
    pub container_fill_opacity: f64,
    pub node_corner_pixels: f64,
    pub signal_spacing_pixels: f64,
    pub signal_pause_pixels: f64,
    pub signal_fan_thinning: f64,
    pub signal_speed_pixels_per_second: f64,
    /// The layers of the shadow under a node with `style.shadow` on, each `[opacity, blur, right, down]`, the blur a
    /// standard deviation, the rest in pixels.
    pub node_shadow_layers: Vec<[f64; 4]>,
    /// The light line along the top edge of a lit face, with `style.face` lit: its distance under the edge and its
    /// width, in pixels.
    pub node_lit_line: [f64; 2],
    /// How much what a pointer does not light fades in an architecture: 0 — not at all, 1 — away.
    pub hover_fade: f64,
    /// How long the pointer rests on an element with a hint before the hint opens, in seconds.
    pub hint_delay_seconds: f64,
    /// The pointer on a tag or on a type in the legend: the ring around every plate of the tag and around the swatch
    /// of the type, in the text colour, pixels; and how much the other plates and legend items fade, 0 — not at
    /// all, 1 — away. A Gantt chart shows neither.
    pub focus_ring_pixels: f64,
    pub focus_fade: f64,
    /// The volume of a node with `style.volume`: how far a thin and a thick tile reach below the face, and how far
    /// each card of a stack lies down and right of the one in front of it, in pixels.
    pub node_volume_depths: [f64; 2],
    pub node_stack_step: f64,
    /// The shapes of nodes: how far a flattened piece of an outline may stand from its curve; the box an outline is
    /// drawn in for a legend swatch, width and height. Pixels.
    pub outline_flatness_pixels: f64,
    pub swatch_reference_pixels: [f64; 2],
    /// The tones of the sides of a tile, each `[rim, right, bottom]`: in the light theme the share of the type
    /// stroke mixed with white; in the dark theme the share of the lightness of the face, in OKLCH, with
    /// `node_side_dark_chroma` of the chroma and the hue of the type stroke.
    pub node_side_light: [f64; 3],
    pub node_side_dark: [f64; 3],
    pub node_side_dark_chroma: f64,
    /// The cards of a stack in the light theme, `[near, far]`: the share of black over the face of the type.
    pub node_stack_light_shade: [f64; 2],
    /// The fill of a child of a node: the OKLCH lightness added to its parent's face — with the fill of the child's
    /// type laid over it — in the light and the dark theme. Positive is lighter.
    pub child_fill_light_shift: f64,
    pub child_fill_dark_shift: f64,
    /// The clear gap between the strokes of lines of other looks at one port — the multiport — across the pieces
    /// they share, in pixels.
    pub multiport_gap: f64,
    /// The extra clear gap, in pixels, between the lane of a band and a lane beside it at a multiport, added to
    /// `multiport_gap`; the picture alone reads it. 0 — the pictures before.
    pub band_lane_gap: f64,
    /// The lanes of a port never lean toward a line of another port nearer than both bodies and the gap; the picture
    /// alone reads it. false — the pictures before.
    pub lanes_keep_off: bool,
    /// The least stem of its own line a crossing gap leaves before a line's head, or before an end with none, in
    /// pixels: a gap nearer moves into the other line of the crossing.
    pub crossing_stem: f64,
    /// How far, in pixels, a line passing under a crossing fades on each side of the crossing point — the radius of
    /// the disc of its mask; 0 — the plain gap cut out of the line.
    pub crossing_fade: f64,
    /// The opacity a line passing under a crossing keeps at the crossing point: the floor of its fade.
    pub crossing_fade_least: f64,
    /// How near the crossing point, in pixels, a line passing under it stays at its floor, `crossing_fade_least`.
    pub crossing_fade_clear: f64,
    /// The length, in pixels, of the exponential along which a line passing under a crossing comes back from its
    /// floor at `crossing_fade_clear` to whole at `crossing_fade`.
    pub crossing_fade_fall: f64,
    /// The stops of that exponential in the picture, dense where it bends most, drawn as straight pieces between them.
    pub crossing_fade_steps: usize,
    /// The font a picture carries cut to exactly the characters it draws; false — the Unicode blocks its text
    /// touches. With it, the Brotli quality of its WOFF2.
    pub font_optimization: bool,
    /// A band's label takes its place by the rule of clean labels (`labels.clear_first`): inside or beside a piece of
    /// its own band that no line of another relation shares before a shared one, and inside off the turns where the
    /// bands of its look join it. Copied from the label settings when the settings are loaded.
    #[serde(skip)]
    pub band_labels_clean: bool,
    /// A label with no clean place takes the place that falls least short of one (`labels.picture_relaxed`). Copied
    /// from the label settings when the settings are loaded.
    #[serde(skip)]
    pub labels_relaxed: bool,
    /// A label with no clean place in its wrap tries the other wraps of its text (`labels.picture_wraps`). Copied from
    /// the label settings when the settings are loaded.
    #[serde(skip)]
    pub labels_wrap: bool,
    /// The other wraps that leave a short word alone on a line come last (`labels.lone_word_letters`). Copied from the
    /// label settings when the settings are loaded.
    #[serde(skip)]
    pub labels_lone_word: usize,
    /// What a label keeps from each end of the straight piece it stands along, rails (`labels.end_inset`): a bundle's
    /// shared stretch holds one label only with it (`pixel_labels::label_bundles`). Copied when the settings are loaded.
    #[serde(skip)]
    pub labels_end_inset: f64,
    /// The ambiguity distance, the gap between labels, the step a label slides by and the reach of a line along it,
    /// rails (`labels.ambiguity_distance`, `labels.label_gap`, `labels.picture_slide`, `labels.read_along_distance`):
    /// what a label of the picture keeps
    /// and how it seeks a place (`pixel_labels::settle_clean_labels`). Copied when the settings are loaded.
    #[serde(skip)]
    pub label_room_rails: [f64; 4],
    pub font_brotli_quality: u8,
    /// Node types by the spec's `type`: legend order, label, icon, theme colours. They are read by
    /// the engine folder (`project.rs`) from `node.types.toml`, not by this file.
    #[serde(default)]
    pub node_types: BTreeMap<String, NodeTypeStyle>,
}

/// The keys of `[tags]`: the plates of the tags of a node, in pixels, and their colours.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TagSettings {
    /// The height of a plate: a line of plates is this high.
    pub plate_height_pixels: f64,
    /// The font of a label, weight 600.
    pub font_pixels: f64,
    /// Left and right inside a plate.
    pub plate_padding_pixels: f64,
    /// The square a tag's picture is fitted into, and the room between it and the label.
    pub picture_pixels: f64,
    pub picture_gap_pixels: f64,
    /// Between two plates of a line, and between two lines.
    pub gap_pixels: f64,
    pub line_gap_pixels: f64,
    /// The radius of the corners of a plate.
    pub corner_pixels: f64,
    /// The two colours a label and a picture choose from by contrast with the fill.
    pub text_light: String,
    pub text_dark: String,
    /// The fills of the tags without a colour of their own, in the light and the dark theme: entry n for the tag n of
    /// the spec, again from the first past the last.
    pub palette_light: Vec<String>,
    pub palette_dark: Vec<String>,
}

/// The keys of `[sequence]`: the sizes of a sequence in pixels — the row of nodes, the steps under it, the loops,
/// the blocks —, the look of its steps and trunks, its activations and its signals.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SequenceSettings {
    pub hover_fade: f64,
    pub node_width_min_pixels: f64,
    pub node_name_lines: usize,
    pub node_name_font_min_pixels: f64,
    pub node_gap_pixels: f64,
    pub row_bottom_pixels: f64,
    pub step_notch_pixels: f64,
    pub step_top_pixels: f64,
    pub label_font_pixels: f64,
    pub label_gap_pixels: f64,
    pub label_inset_pixels: f64,
    pub loop_width_pixels: f64,
    pub loop_height_pixels: f64,
    pub loop_label_gap_pixels: f64,
    pub loop_last_room_pixels: f64,
    pub reply_word_room_pixels: f64,
    pub trunk_tail_pixels: f64,
    pub block_top_pixels: f64,
    pub block_title_pixels: f64,
    pub block_bottom_pixels: f64,
    pub block_side_pixels: f64,
    pub block_inset_pixels: f64,
    pub step_color: StepColor,
    pub step_width_pixels: f64,
    pub trunk_opacity: f64,
    pub trunk_width_pixels: f64,
    /// A dashed step: its dash and its gap, pixels.
    pub step_dash_pixels: [f64; 2],
    /// The line of a frame — around nodes or a block of steps — whose container names none.
    pub frame_line: crate::spec::LineStyle,
    /// The outline of a frame: its width in pixels and its share of opacity.
    pub frame_width_pixels: f64,
    pub frame_opacity: f64,
    /// The share of opacity of the fill of a frame of these types, in place of `render.container_fill_opacity`.
    pub frame_fill_opacity: BTreeMap<String, f64>,
    pub activation_width_pixels: f64,
    pub activation_margin_pixels: f64,
    pub activation_stub_pixels: f64,
    pub signal_slot_seconds: f64,
    pub signal_fastest_pixels_per_second: f64,
    pub signal_round_pause_seconds: f64,
    pub signal_interval_seconds: f64,
    pub hover_slot_seconds: f64,
    pub hover_fastest_pixels_per_second: f64,
}

/// The keys of `[grid]`: the drawing of the author's grid.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GridSettings {
    /// The room of a row or a column that holds no node, pixels: a thin frame of its title alone.
    pub empty_band_pixels: f64,
    /// A cell drawn as a frame, pixels: from its top border to the top of its title plate.
    pub title_inset_pixels: f64,
    /// A cell drawn as a frame, pixels: from the bottom of its title plate to what the cell holds.
    pub title_gap_pixels: f64,
    /// An area of a table, pixels: from the bottom of its title to what the area holds.
    pub area_title_gap_pixels: f64,
    /// A cell, pixels: from what it holds to its bottom border; a cell of a table keeps as much above what it holds.
    pub bottom_pixels: f64,
    /// A cell, pixels: from what it holds to its left and right borders.
    pub side_pixels: f64,
    /// A table, pixels: the widest the column of row titles grows; a longer title wraps by words.
    pub title_column_max_pixels: f64,
    /// A table, pixels: from the border of a title cell to its text, on every side.
    pub title_padding_pixels: f64,
    /// A table, pixels: the font of the titles of the rows and the columns.
    pub title_font_pixels: f64,
    /// A table, pixels: between two lines of a title, over the font.
    pub title_line_gap_pixels: f64,
    /// A table, pixels: the width of its separators, its outer border and the borders of its title strips.
    pub separator_pixels: f64,
    /// A table, pixels: the font of the description of a row or a column, under its title.
    pub description_font_pixels: f64,
    /// A table, pixels: between two lines of a description, over the font.
    pub description_line_gap_pixels: f64,
}

/// The keys of `[gantt]`: the sizes of a Gantt chart in pixels — the picture, the header of periods, the columns of
/// the group labels, the bars and their labels, the rows and the bands, the arrows and the today line.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GanttSettings {
    pub width_pixels: f64,
    pub page_aspect: f64,
    pub label_column_max_pixels: f64,
    pub outer_column_pixels: f64,
    pub header_height_pixels: f64,
    pub label_font_pixels: f64,
    pub group_font_pixels: f64,
    pub group_line_gap_pixels: f64,
    pub group_label_lines_max: usize,
    pub bar_line_pixels: f64,
    pub label_line_step_pixels: f64,
    pub label_lines_max: usize,
    pub outside_label_width_pixels: f64,
    pub row_gap_pixels: f64,
    pub point_pixels: f64,
    pub bar_min_pixels: f64,
    pub bar_shift_pixels: f64,
    pub milestone_overlap_pixels: f64,
    pub cut_overhang_pixels: f64,
    pub cut_wave_pixels: f64,
    pub label_inset_pixels: f64,
    pub label_gap_pixels: f64,
    pub picture_pixels: f64,
    pub band_padding_pixels: f64,
    pub arrow_stub_pixels: f64,
    pub hover_fade: f64,
    pub today_width_pixels: f64,
    pub today_mark_pixels: f64,
    pub description_gap_pixels: f64,
}

/// The colour of the steps of a sequence.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StepColor {
    /// The colour of relations of every diagram.
    Neutral,
    /// The line colour of the type of the node the step leaves.
    Source,
    /// The colour of the primary text.
    Text,
}

/// Node type: everything that distinguishes the type in the picture. Geometry carries its nodes' types, so the SVG
/// is drawn from ready geometry without settings.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct NodeTypeStyle {
    /// Legend position: smaller is further left.
    pub order: i32,
    pub legend: String,
    /// Icon file: an SVG in a 16 × 16 square. A relative path starts at the folder of the file that sets it.
    pub icon: String,
    /// Icon markup inside the root `<svg>`: read from `icon` by the engine folder (`project.rs`).
    #[serde(default)]
    pub icon_svg: String,
    /// The icon is an author's: named by a type of the project or the spec, or by the element, not by the engine's
    /// own types. A shaped node shows the icon of its type only so (`shows_type_mark`). Set by the book.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub icon_named: bool,
    pub light: ThemeColors,
    pub dark: ThemeColors,
    /// How the relations of this type look: its fields stand in the type beside the fields of its nodes. None named —
    /// today's neutral line.
    #[serde(flatten)]
    pub look: RelationLook,
    /// CSS declarations of the elements of the type: one rule of the picture, applied to each element as a whole.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub css: String,
    /// The types this one is made of, itself first: the classes `type-<id>` of its legend item. Set by the book.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lineage: Vec<String>,
    /// The shape of the type's nodes and frames as written: a name of the catalogue or an outline of one's own, the
    /// room it takes from the content and where the text stands (`shapes.rs`). None — today's box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<serde_json::Value>,
}

impl NodeTypeStyle {
    /// The shape of the type, resolved against the catalogue; None — today's box with nothing changed. The error says
    /// what is wrong with it.
    pub fn resolved_shape(&self) -> Result<Option<crate::shapes::Shape>, String> {
        let set = |value: &Option<serde_json::Value>| value.clone().filter(|value| value.as_str() != Some(crate::cascade::RESET) && !value.is_null());
        let (shape, padding, text) = (set(&self.shape), set(&self.padding), set(&self.text));
        Ok(crate::shapes::resolve(shape.as_ref(), padding.as_ref(), text.as_ref())?.filter(|shape| !shape.is_plain()))
    }

    /// Whether a node of the type shows its small icon: on the plain box always; on another shape only an icon an
    /// author named (`icon_named`) — the outline already tells the kind of the thing.
    pub fn shows_type_mark(&self, shaped: bool) -> bool {
        !shaped || self.icon_named
    }

    /// The shape of the type, checked when the type was read.
    pub fn shape(&self) -> Option<crate::shapes::Shape> {
        self.resolved_shape().ok().flatten()
    }

    /// The relation look of the type; none when the type names no field of it.
    pub fn relation(&self) -> Option<&RelationLook> {
        (self.look != RelationLook::default()).then_some(&self.look)
    }
}

/// The look of the relations of a type: their colour, width, line and heads, or a band. A band is filled with the
/// fill of the nodes of its type and outlined with their border.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct RelationLook {
    /// The colour of the lines and their heads in both themes; `color_dark` wins over it in the dark theme. None — the
    /// colour of every relation; for a band, the border of the nodes of its type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_dark: Option<String>,
    /// The width of the line, pixels; none — the width of every relation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// The line; a relation's own `line` wins over it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<crate::spec::LineStyle>,
    /// The heads at the start and at the end, names of the head catalogue; none — no head at the start, the arrow of
    /// every relation at the end, `block` at the end of a band.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    /// A band instead of a line: a wide line drawn as a shape with an outline and a fill, this many pixels wide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct ThemeColors {
    pub fill: String,
    pub stroke: String,
}

impl Settings {
    /// The settings a search evaluates its candidates with: without the relaxed label tiers, so a label with no strict
    /// place costs the search what a missing one does; the tiers place it only in the picture drawn.
    pub fn for_search(&self) -> Settings {
        let mut settings = self.clone();
        settings.labels.strict_only = true;
        settings.routing.first_tree_shape = settings.search.one_tree_shape;
        settings.routing.search_port_plan = true;
        // The straight-band bonus chooses among the routings of the picture's placement only: the search never sees it.
        settings.routing.straight_band_bonus = 0.0;
        // The quick mode measures every shape: its few evaluations gain nothing from fewer, and it judges by them.
        settings.routing.tree_shapes_measured = if settings.quick.on { 0 } else { settings.search.tree_shapes_measured };
        settings
    }

    /// Built-in settings, overlaid by the caller's file if given.
    pub fn load(overrides_file: Option<&Path>) -> Result<Settings, String> {
        Settings::load_over(None, overrides_file)
    }

    /// Built-in settings, overlaid by the settings of the project, then by the caller's file if given.
    pub fn load_over(project: Option<toml::Table>, overrides_file: Option<&Path>) -> Result<Settings, String> {
        let mut merged: toml::Table = DEFAULT_SETTINGS_TOML
            .parse()
            .map_err(|error| format!("built-in settings: {error}"))?;
        if let Some(project) = project {
            merge_tables(&mut merged, project);
        }
        if let Some(file) = overrides_file {
            let text = std::fs::read_to_string(file)
                .map_err(|error| format!("{}: {error}", file.display()))?;
            let overrides: toml::Table = text
                .parse()
                .map_err(|error| format!("{}: {error}", file.display()))?;
            merge_tables(&mut merged, overrides);
        }
        let mut settings: Settings = toml::Value::Table(merged)
            .try_into()
            .map_err(|error| format!("settings: {error}"))?;
        settings.search.more_ports = settings.routing.ports_per_side > 1;
        settings.render.band_labels_clean = settings.labels.clear_first;
        settings.render.labels_relaxed = settings.labels.picture_relaxed;
        settings.render.labels_wrap = settings.labels.picture_wraps;
        settings.render.labels_lone_word = settings.labels.lone_word_letters;
        settings.render.labels_end_inset = settings.labels.end_inset;
        settings.render.label_room_rails = [settings.labels.ambiguity_distance, settings.labels.label_gap, settings.labels.picture_slide, settings.labels.read_along_distance];
        Ok(settings)
    }

    /// Built-in settings and node types from the engine folder: for tests.
    #[cfg(test)]
    pub fn for_tests() -> Settings {
        let mut settings = Settings::load(None).unwrap();
        settings.book = crate::cascade::engine_book();
        settings.render.node_types = settings.book.node_types(&[]).unwrap();
        settings
    }

    /// The same with the keys of a fan routed as one whole, of bundles, of ports and of the look of the picture, and
    /// `fan_center` tuned with them, at the values that give the scores and pictures the engine drew before them
    /// (`docs/algorithm.md` §9): for a test that turns one of them on alone.
    #[cfg(test)]
    pub fn for_tests_without_fan_keys() -> Settings {
        let mut settings = Settings::for_tests();
        let costs = &mut settings.score.costs;
        costs.stick_out = 0.0;
        (costs.band_level, costs.band_level_rail, costs.band_turn) = (0.0, 0.0, 0.0);
        costs.extra_port = 0.0;
        let signs = &mut costs.signs;
        (signs.side, signs.trunk, signs.crossing, signs.line, signs.gap, signs.comb, signs.shape) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        (signs.port, signs.center) = (SignPrice { gathered: 0.0, explicit: 0.0 }, SignPrice { gathered: 0.0, explicit: 0.0 });
        (settings.score.band_bend_factor, settings.score.band_length_factor) = (1.0, 1.0);
        let routing = &mut settings.routing;
        (routing.fan_tree_step, routing.hub_frame_factor, routing.ports_per_side) = (1.0, 0.0, 1);
        routing.band_chain_growth = 0;
        routing.port_plan = false;
        routing.head_room = false;
        settings.search.more_ports = false;
        settings.search.final_swap_ports = 0;
        settings.search.final_chain_ports = 0;
        settings.search.final_refold_cells = 0;
        settings.score.costs.grid_along = 0.0;
        settings.labels.strict_only = true;
        settings
    }
}

/// Merges a table over a table: nested tables by key, other values are replaced.
pub(crate) fn merge_tables(base: &mut toml::Table, overrides: toml::Table) {
    for (key, value) in overrides {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(base_table)), toml::Value::Table(override_table)) => {
                merge_tables(base_table, override_table)
            }
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_replace_only_given_keys() {
        let mut base: toml::Table = DEFAULT_SETTINGS_TOML.parse().unwrap();
        let original: Settings = toml::Value::Table(base.clone()).try_into().unwrap();
        let overrides: toml::Table =
            "[render]\nlegend_title = \"Key\"\n[search]\nlineages = 3\n"
                .parse()
                .unwrap();
        merge_tables(&mut base, overrides);
        let settings: Settings = toml::Value::Table(base).try_into().unwrap();
        assert_eq!(settings.render.legend_title, "Key");
        assert_eq!(settings.render.canvas_margin_pixels, original.render.canvas_margin_pixels);
        assert_eq!(settings.render.container_fill_opacity, original.render.container_fill_opacity);
        assert_eq!(settings.search.lineages, 3);
        assert_eq!(settings.search.members_per_lineage, original.search.members_per_lineage);
    }
}
