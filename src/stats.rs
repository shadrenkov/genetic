//! Inheritance counters for profiling, kept when GENETIC_STATS is set: children with a parent, of them on the
//! parent's slot layout; relations the child keeps, of them laid on the parent's path; relations the move reroutes.
//! Then the passes of an evaluation and the CPU time of its phases, the meter of the search's speed.

use cpu_time::ThreadTime;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;
pub static CHILDREN: AtomicUsize = AtomicUsize::new(0);
pub static SAME_LAYOUT: AtomicUsize = AtomicUsize::new(0);
pub static KEPT: AtomicUsize = AtomicUsize::new(0);
pub static INHERITED: AtomicUsize = AtomicUsize::new(0);
pub static CHANGED: AtomicUsize = AtomicUsize::new(0);
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("GENETIC_STATS").is_some())
}
pub fn add(counter: &AtomicUsize, value: usize) {
    if enabled() {
        counter.fetch_add(value, Ordering::Relaxed);
    }
}
/// Children the moves built and checked for validity: valid as built, valid after a flow repair, dropped as
/// invalid.
pub static BUILT_VALID: AtomicUsize = AtomicUsize::new(0);
pub static BUILT_REPAIRED: AtomicUsize = AtomicUsize::new(0);
pub static BUILT_INVALID: AtomicUsize = AtomicUsize::new(0);
/// Validity counters since the last take, reset to zero: valid, repaired, invalid.
pub fn take_built() -> [usize; 3] {
    [&BUILT_VALID, &BUILT_REPAIRED, &BUILT_INVALID].map(|counter| counter.swap(0, Ordering::Relaxed))
}
/// Counters since the last take, reset to zero.
pub fn take() -> [usize; 5] {
    [&CHILDREN, &SAME_LAYOUT, &KEPT, &INHERITED, &CHANGED].map(|counter| counter.swap(0, Ordering::Relaxed))
}

/// Passes of `evaluate_once`: every pass, those cut off by the bound, the second passes with the split at the
/// source, the passes on genes widened by rails on demand, the routings started anew for a band no corridor held.
pub static PASSES: AtomicUsize = AtomicUsize::new(0);
pub static CUT_OFF: AtomicUsize = AtomicUsize::new(0);
pub static SPLIT_PASSES: AtomicUsize = AtomicUsize::new(0);
pub static WIDENINGS: AtomicUsize = AtomicUsize::new(0);
pub static BAND_REROUTES: AtomicUsize = AtomicUsize::new(0);
/// Bands routed as lines in the pass that lost them (`routing.bands_in_one_pass`).
pub static BAND_LINES: AtomicUsize = AtomicUsize::new(0);
/// Routings of one evaluation, the corridors where a relation got stuck widened by a rail and the relations laid
/// already kept on their hub paths (`routing.line_rails_rounds`).
pub static LINE_RAIL_ROUNDS: AtomicUsize = AtomicUsize::new(0);
/// Fan blocks that found no routing as a block and had their relations routed one by one.
pub static BLOCK_LINES: AtomicUsize = AtomicUsize::new(0);
/// Layouts a chain met again and took from the cache of the chains (`search.chain_cache_size`).
pub static CHAIN_HITS: AtomicUsize = AtomicUsize::new(0);
/// Routed layouts — a pass with its rounds of rails —, those with an unrouted relation after the first routing,
/// and those with one at the end.
pub static ROUTED: AtomicUsize = AtomicUsize::new(0);
pub static UNROUTED_FIRST: AtomicUsize = AtomicUsize::new(0);
pub static UNROUTED_LAST: AtomicUsize = AtomicUsize::new(0);
/// Routes into a port with lanes checked against their room, and those refused: the room was not free
/// (`routing.lane_room`).
pub static LANE_CHECKS: AtomicUsize = AtomicUsize::new(0);
pub static LANE_REFUSALS: AtomicUsize = AtomicUsize::new(0);

/// A phase of `evaluate_once`, in the order they run.
#[derive(Clone, Copy)]
pub enum Phase {
    /// The fan plan, the corridor needs, the slot layout and the router.
    Slots,
    /// The hub graph and its usage table.
    Hubs,
    /// Every routing unit, with the routings started anew for bands.
    Routing,
    /// The forks realigned and the routing score.
    Score,
    /// The labels and the final score; a pass cut off by the bound has none.
    Labels,
}

impl Phase {
    pub const ALL: [Phase; 5] = [Phase::Slots, Phase::Hubs, Phase::Routing, Phase::Score, Phase::Labels];
    pub fn name(self) -> &'static str {
        match self {
            Phase::Slots => "slots",
            Phase::Hubs => "hubs",
            Phase::Routing => "routing",
            Phase::Score => "score",
            Phase::Labels => "labels",
        }
    }
}

/// CPU nanoseconds of the evaluating threads by phase, summed over threads.
static PHASE_NANOS: [AtomicU64; Phase::ALL.len()] = [const { AtomicU64::new(0) }; Phase::ALL.len()];
/// CPU nanoseconds of the evaluations of genes widened by rails on demand, summed over threads.
static WIDENING_NANOS: AtomicU64 = AtomicU64::new(0);

/// The CPU clock of the evaluating thread for the rails on demand, read only when the counters are on.
pub fn widening_clock() -> Option<ThreadTime> {
    enabled().then(ThreadTime::now)
}

/// Adds the CPU time since `start` to the rails on demand.
pub fn widening_lap(start: Option<ThreadTime>) {
    if let Some(start) = start {
        WIDENING_NANOS.fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

/// The CPU clock of the evaluating thread, read only when the counters are on: off, a lap costs a branch.
pub struct PhaseClock(Option<ThreadTime>);

impl PhaseClock {
    pub fn start() -> PhaseClock {
        PhaseClock(enabled().then(ThreadTime::now))
    }
    /// Adds the CPU time since the last lap to the phase.
    pub fn lap(&mut self, phase: Phase) {
        if let Some(last) = self.0.as_mut() {
            let now = ThreadTime::now();
            let spent = now.as_duration().saturating_sub(last.as_duration());
            PHASE_NANOS[phase as usize].fetch_add(spent.as_nanos() as u64, Ordering::Relaxed);
            *last = now;
        }
    }
}

/// What the passes of `evaluate_once` did since the last take; the counters are reset to zero.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PassStats {
    pub passes: usize,
    pub cut_off: usize,
    pub split_passes: usize,
    pub widenings: usize,
    pub band_reroutes: usize,
    pub band_lines: usize,
    pub line_rail_rounds: usize,
    pub block_lines: usize,
    pub chain_hits: usize,
    pub routed: usize,
    pub unrouted_first: usize,
    pub unrouted_last: usize,
    pub lane_checks: usize,
    pub lane_refusals: usize,
    /// CPU seconds of the evaluations widened by rails on demand, within the phases.
    pub widening_seconds: f64,
    /// CPU seconds by phase name.
    pub phase_seconds: BTreeMap<&'static str, f64>,
}

pub fn take_passes() -> PassStats {
    let take = |counter: &AtomicUsize| counter.swap(0, Ordering::Relaxed);
    PassStats {
        passes: take(&PASSES),
        cut_off: take(&CUT_OFF),
        split_passes: take(&SPLIT_PASSES),
        widenings: take(&WIDENINGS),
        band_reroutes: take(&BAND_REROUTES),
        band_lines: take(&BAND_LINES),
        line_rail_rounds: take(&LINE_RAIL_ROUNDS),
        block_lines: take(&BLOCK_LINES),
        chain_hits: take(&CHAIN_HITS),
        routed: take(&ROUTED),
        unrouted_first: take(&UNROUTED_FIRST),
        unrouted_last: take(&UNROUTED_LAST),
        lane_checks: take(&LANE_CHECKS),
        lane_refusals: take(&LANE_REFUSALS),
        widening_seconds: Duration::from_nanos(WIDENING_NANOS.swap(0, Ordering::Relaxed)).as_secs_f64(),
        phase_seconds: Phase::ALL
            .iter()
            .map(|&phase| {
                let nanos = PHASE_NANOS[phase as usize].swap(0, Ordering::Relaxed);
                (phase.name(), Duration::from_nanos(nanos).as_secs_f64())
            })
            .collect(),
    }
}
