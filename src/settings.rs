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
    pub score: ScoreSettings,
    pub routing: RoutingSettings,
    pub labels: LabelSettings,
    pub sizes: SizeSettings,
    pub compaction: CompactionSettings,
    pub render: RenderSettings,
    pub sequence: SequenceSettings,
    pub gantt: GanttSettings,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchSettings {
    pub cpu_budget_seconds: f64,
    pub wall_budget_seconds: f64,
    pub max_evaluations: usize,
    pub stop_after_stagnant_generations: usize,
    pub stagnation_of: StagnationOf,
    pub random_seed: u32,
    pub threads: usize,
    pub initial_population: usize,
    pub children_per_generation: usize,
    pub lineages: usize,
    pub members_per_lineage: usize,
    pub lineage_grace_generations: usize,
    pub improvement_window_generations: usize,
    pub min_improvement_share: f64,
    pub leaders: usize,
    pub twins_lose_members: bool,
    pub twin_grace_generations: usize,
    pub distinct_seed_compositions: bool,
    pub defects_considered: usize,
    pub defects_per_parent: usize,
    pub max_variants_per_operator: usize,
    pub random_move_chance: f64,
    pub random_swap_containers: RandomCall,
    pub random_swap_containers_chance: f64,
    pub random_flow_kind: RandomCall,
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
    pub compact_reroute_near: bool,
    pub clear_avoided_on_move: bool,
    /// Weight of each defect kind in the search's choice of a defect to fix, by kind name; a missing kind weighs 1,
    /// weight 0 leaves the kind out of the choice.
    #[serde(default)]
    pub defect_weights: BTreeMap<String, f64>,
    /// Settings of the moves that answer defects.
    #[serde(default)]
    pub unified: UnifiedMoves,
}

/// Settings of the moves that answer defects: optional moves and the share of fallbacks.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct UnifiedMoves {
    /// `compact outer` from a defect: a fallback of the `containerEmpty` defect pushes inward the outermost line of the
    /// layout on which the defect's frame has both a node and an empty cell.
    #[serde(default)]
    pub compact_outer: bool,
    /// `reroute orders` from a defect: the main move of the `unrouted` defect and a fallback of `label` route the same
    /// cells anew in each of the other routing orders.
    #[serde(default)]
    pub reroute_orders: bool,
    /// The search answers a defect with the main move of its row of the `DEFECTS` table; this is the chance that it
    /// takes one of the row's fallbacks instead.
    pub fallback_chance: f64,
    /// `fallback_chance` of single rows, by the row's name — a defect kind or a kind with its case,
    /// `fan loose`. The case name wins over the kind name.
    pub fallback_chances: BTreeMap<String, f64>,
}

/// Whose stagnation stops the search after `stop_after_stagnant_generations`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StagnationOf {
    /// The best score of the search did not change.
    Best,
    /// No lineage alive improved its own best score.
    Lineages,
}

/// How the search calls a random move — one no defect asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RandomCall {
    /// The move is not called.
    Off,
    /// A child of any parent makes the move with the move's chance.
    Chance,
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
    pub margin_cells: i32,
    pub sink_bias: f64,
    pub fan_below_chance: f64,
    pub temporary_fan_chance: f64,
    pub main_path_chance: f64,
    pub uniform_frames_chance: f64,
    pub compact_chance: f64,
    pub compact_stretch: [f64; 2],
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScoreSettings {
    pub primary_multiplier: f64,
    pub secondary_multiplier: f64,
    pub bend_progression: f64,
    pub soft_bends: usize,
    pub detour_allowance: f64,
    pub secondary_flow_factor: f64,
    pub secondary_against_flow: f64,
    pub scc_direction_factor: f64,
    pub fan_trunk_ratio: f64,
    pub label_bad_threshold: f64,
    /// Every score term yields a defect whose penalty is its share of the term; false — the defects of change 46.
    pub complete_defects: bool,
    pub frame_min_gap: f64,
    /// Temporary: what `frame_align` counts. To be removed once one behaviour is chosen.
    pub frame_align_by: FrameAlignBy,
    /// The ends of a fan anchor a line for `sparse_line`, like its shared node.
    pub sparse_line_fan_ends: bool,
    /// A junction among lines of several groups counts even when they leave one node or enter one node.
    pub junction_of_one_node: bool,
    pub costs: ScoreCosts,
}

/// What `frame_align` counts among sibling frames. Temporary switch: one behaviour stays, the switch goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FrameAlignBy {
    /// A pair one above the other or side by side: each border of the pair off the line. A pair that shares no row
    /// and no column pays nothing.
    Pairs,
    /// A frame against the sibling it is aligned with best: each border short of two shared ones — the left and the
    /// right, or the top and the bottom.
    Borders,
    /// Each of the four borders of a frame that lies on the line of the same border of no sibling.
    Each,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScoreCosts {
    pub unrouted: f64,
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
    pub split_misaligned: f64,
    pub mixed_port: f64,
    pub shared_port: f64,
    pub parallel_shared_port: f64,
    pub shared_length: f64,
    pub fan_spread: f64,
    pub fan_gap: f64,
    pub fan_no_trunk: f64,
    pub fan_comb: f64,
    pub fan_center: f64,
    pub fan_sides: f64,
    pub fan_split: f64,
    pub label: f64,
    pub label_missing: f64,
    /// A fan's shared label off the root of the fan's tree, per label; 0 — free, and the label takes its best piece.
    pub fan_label_leaf: f64,
    pub frame_collision: f64,
    pub frame_bottom_shared: f64,
    pub frame_crossing: f64,
    pub container_empty: f64,
    pub sparse_line: f64,
    pub sparse_line_free: f64,
    pub frame_align: f64,
    pub frame_size: f64,
    pub flow_size: f64,
    pub flow_line: f64,
    pub flow_gap: f64,
    pub area: f64,
    pub per_row: f64,
    pub expansion: f64,
    pub columns: SizeCosts,
    pub rows: SizeCosts,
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
    pub inherit_shifted: bool,
    pub strict_sides: bool,
    pub strict_one_way: bool,
    pub split_at_source: bool,
    pub extra_rails_over_room: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelSettings {
    pub shared_port_zone: f64,
    pub ambiguity_distance: f64,
    pub ambiguity_per_line: bool,
    pub max_candidates: usize,
    pub min_run_for_label: f64,
    pub end_inset: f64,
    pub long_run: f64,
    pub label_gap: f64,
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
    /// The widest common width of a diagram in which a node has a table.
    pub node_width_max_table_pixels: f64,
    /// A table of more rows gets the advice to shorten it.
    pub table_rows_advice: usize,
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
    /// A leading step number `N. ` of a relation label is drawn as the number on a small filled plate; false — as plain text.
    pub step_badges: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompactionSettings {
    pub min_gap_rails: i32,
    pub label_inset_rails: f64,
    pub arrow_rails: f64,
    pub label_gap_rails: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderSettings {
    pub canvas_margin_pixels: f64,
    pub legend_gap_pixels: f64,
    pub legend_title: String,
    pub label_background: LabelBackground,
    pub label_overlap_margin_pixels: f64,
    pub container_fill_opacity: f64,
    pub node_corner_pixels: f64,
    pub signals: bool,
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
    /// The volume of a node with `style.volume`: how far a thin and a thick tile reach below the face, and how far
    /// each card of a stack lies down and right of the one in front of it, in pixels.
    pub node_volume_depths: [f64; 2],
    pub node_stack_step: f64,
    /// The tones of the sides of a tile, each `[rim, right, bottom]`: in the light theme the share of the type
    /// stroke mixed with white; in the dark theme the share of the lightness of the face, in OKLCH, with
    /// `node_side_dark_chroma` of the chroma and the hue of the type stroke.
    pub node_side_light: [f64; 3],
    pub node_side_dark: [f64; 3],
    pub node_side_dark_chroma: f64,
    /// The cards of a stack in the light theme, `[near, far]`: the share of black over the face of the type.
    pub node_stack_light_shade: [f64; 2],
    /// Node types by the spec's `type`: legend order, label, icon, theme colours. They are read by
    /// the engine folder (`home.rs`) from `node.types.toml`, not by this file.
    #[serde(default)]
    pub node_types: BTreeMap<String, NodeTypeStyle>,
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
    pub step_rise: bool,
    pub step_notch_pixels: f64,
    pub step_top_pixels: f64,
    pub label_font_pixels: f64,
    pub hint_font_pixels: f64,
    pub label_gap_pixels: f64,
    pub label_inset_pixels: f64,
    pub loop_width_pixels: f64,
    pub loop_height_pixels: f64,
    pub loop_label_gap_pixels: f64,
    pub loop_last_room_pixels: f64,
    pub reply_word_room_pixels: f64,
    pub loop_hint_room_pixels: f64,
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
    pub trunk_dashed_opacity: f64,
    pub trunk_line: TrunkLine,
    pub activation_width_pixels: f64,
    pub activation_margin_pixels: f64,
    pub activation_stub_pixels: f64,
    pub signal_round: bool,
    pub signal_slot_seconds: f64,
    pub signal_fastest_pixels_per_second: f64,
    pub signal_round_pause_seconds: f64,
    pub signal_interval_seconds: f64,
    pub hover_round: bool,
    pub hover_slot_seconds: f64,
    pub hover_fastest_pixels_per_second: f64,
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

/// The line of the trunks of a sequence.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TrunkLine {
    /// Dashed in a picture that draws activations, solid in one that does not.
    Auto,
    Solid,
    Dashed,
    Dotted,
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

/// Background plate under frame titles and relation labels.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LabelBackground {
    /// Every frame title and relation label gets a plate.
    Always,
    /// No plates.
    Never,
    /// A relation label gets a plate only where it lies over something; frame titles get none.
    Auto,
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
    /// Icon markup inside the root `<svg>`: read from `icon` by the engine folder (`home.rs`).
    #[serde(default)]
    pub icon_svg: String,
    pub light: ThemeColors,
    pub dark: ThemeColors,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct ThemeColors {
    pub fill: String,
    pub stroke: String,
}

impl Settings {
    /// Built-in settings, overlaid by the caller's file if given.
    pub fn load(overrides_file: Option<&Path>) -> Result<Settings, String> {
        let mut merged: toml::Table = DEFAULT_SETTINGS_TOML
            .parse()
            .map_err(|error| format!("built-in settings: {error}"))?;
        if let Some(file) = overrides_file {
            let text = std::fs::read_to_string(file)
                .map_err(|error| format!("{}: {error}", file.display()))?;
            let overrides: toml::Table = text
                .parse()
                .map_err(|error| format!("{}: {error}", file.display()))?;
            merge_tables(&mut merged, overrides);
        }
        toml::Value::Table(merged)
            .try_into()
            .map_err(|error| format!("settings: {error}"))
    }

    /// Built-in settings and node types from the engine folder: for tests.
    #[cfg(test)]
    pub fn for_tests() -> Settings {
        let mut settings = Settings::load(None).unwrap();
        settings.render.node_types = crate::home::tests::home().node_types(None).unwrap();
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
    fn default_settings_parse() {
        let settings = Settings::load(None).unwrap();
        assert_eq!(settings.sizes.rail_pixels, 12.0);
        assert!(settings.render.node_types.is_empty());
    }

    #[test]
    fn overrides_replace_only_given_keys() {
        let mut base: toml::Table = DEFAULT_SETTINGS_TOML.parse().unwrap();
        let overrides: toml::Table =
            "[render]\nlegend_title = \"Key\"\n[search]\nlineages = 3\n"
                .parse()
                .unwrap();
        merge_tables(&mut base, overrides);
        let settings: Settings = toml::Value::Table(base).try_into().unwrap();
        assert_eq!(settings.render.legend_title, "Key");
        assert_eq!(settings.render.canvas_margin_pixels, 24.0);
        assert_eq!(settings.render.label_background, LabelBackground::Auto);
        assert_eq!(settings.render.container_fill_opacity, 0.3);
        assert_eq!(settings.search.lineages, 3);
        assert_eq!(settings.search.members_per_lineage, 4);
    }
}
