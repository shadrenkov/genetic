//! The routing of a placement: routes, ports, labels, bundles and their score; the laying of a picture and its correction loop.

pub mod evaluation;
pub mod router;
pub mod hubs;
pub mod bundles;
pub mod multiport;
pub mod port_plan;
pub mod labels;
pub mod terms;
pub mod corrections;
pub mod reroutes;
pub mod lay;
pub mod pixel_labels;
