//! The contract between the placement and the routing: the search places nodes and asks the routing what a placement
//! costs; it never reads how the routes are laid. `Laid` is the routing's result of one layout — the routes, their score
//! and the choices it made —, held by the search as it comes back and handed back as the parent of a child.

use crate::genes::Laying;
use crate::graph::DiagramGraph;
use crate::score::Score;
use crate::settings::Settings;
use crate::sizes::RailSizes;

/// A routing of placements for the search.
pub trait Routing: Sync {
    /// The routes of one layout and their score, opaque to the search.
    type Laid: Routes;

    /// The diagram the routing lays.
    fn graph(&self) -> &DiagramGraph;

    /// The sizes of its slots and rails.
    fn sizes(&self) -> &RailSizes;

    /// The settings of the run.
    fn settings(&self) -> &Settings;

    /// The routes of a child, laid on its parent's where the child left them alone, and their score; none when the
    /// score would reach `limit`, the bound the child must beat.
    fn estimate(&self, genes: &Laying, parent: Option<&Self::Laid>, limit: f64) -> Option<Self::Laid>;
}

/// What the search reads of a layout laid.
pub trait Routes: Clone + Send + Sync {
    /// The score of the layout.
    fn score(&self) -> &Score;

    /// The choices the routing made for the layout written into its genes — the relations split at their source, the
    /// shapes of the fan trees, the rails added to corridors —, for the candidate that keeps it.
    fn keep(&self, genes: &mut Laying);
}
