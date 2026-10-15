//! Hub graph over the rail grid. Vertical bands V0 … V2k: an even band is the corridor before a column, an odd
//! one is the column interior; horizontal bands H0 … H2m likewise for rows. Hub (i, j) is the crossing of Vi and Hj;
//! it is missing only inside a node — in its cells and in the corridors between the rows it covers. An edge is a step between neighbouring hubs along one band. Edge capacity is
//! the band rails that span the whole stretch, minus a reserve for turning. Details —
//! docs/algorithm.md.

use crate::grid::{BLOCKED, HORIZONTAL_FRAME_BAND, RailGrid, STEP_X, STEP_Y, VERTICAL_FRAME_BAND};

/// Band: rails from `from` to `to` inclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lane {
    pub from: i32,
    pub to: i32,
}

impl Lane {
    pub fn middle(self) -> i32 {
        (self.from + self.to) / 2
    }
}

#[derive(Debug, Clone)]
pub struct HubGraph {
    pub vertical: Vec<Lane>,
    pub horizontal: Vec<Lane>,
    /// Whether hub (i, j) exists: index i + j × number of vertical bands.
    pub exists: Vec<bool>,
    /// Capacity of a step from a hub in a direction: index hub × 4 + direction.
    pub capacity: Vec<u16>,
    /// Node → hub (i, j) of the interior of its top cell.
    pub node_cells: Vec<(usize, usize)>,
    /// Node → hubs on its sides: right, bottom, left, top.
    side_hubs: Vec<[usize; 4]>,
    centers: Vec<(i32, i32)>,
}

impl HubGraph {
    pub fn build(
        grid: &RailGrid,
        node_width: i32,
        node_height: i32,
        min_run: i32,
        cells: impl Iterator<Item = (usize, usize, usize)>,
    ) -> HubGraph {
        let vertical = lanes(&grid.column_starts, node_width, grid.width as i32);
        let horizontal = lanes(&grid.row_starts, node_height, grid.height as i32);
        let (width, height) = (vertical.len(), horizontal.len());
        let mut exists = vec![true; width * height];
        // A node of `span` rows takes the hubs of its cells and of the corridors between them. Its left and right
        // side hubs stand beside the middle covered row, the upper of two; the bottom one under the last row.
        let mut node_cells = Vec::new();
        let mut side_hubs = Vec::new();
        for (column, row, span) in cells {
            let (i, top) = (2 * column + 1, 2 * row + 1);
            let (middle, bottom) = (top + (span - 1) / 2 * 2, top + (span - 1) * 2);
            for j in top..=bottom {
                exists[i + j * width] = false;
            }
            node_cells.push((i, top));
            side_hubs.push([
                i + 1 + middle * width,
                i + (bottom + 1) * width,
                i - 1 + middle * width,
                i + (top - 1) * width,
            ]);
        }
        let mut graph = HubGraph {
            vertical,
            horizontal,
            exists,
            capacity: vec![0; width * height * 4],
            node_cells,
            side_hubs,
            centers: Vec::new(),
        };
        graph.centers = (0..width * height)
            .map(|hub| {
                let (i, j) = (hub % width, hub / width);
                (graph.vertical[i].middle(), graph.horizontal[j].middle())
            })
            .collect();
        for j in 0..height {
            for i in 0..width {
                for direction in 0..4 {
                    if let Some(next) = graph.neighbour(i + j * width, direction) {
                        let capacity = graph.lane_capacity(grid, i + j * width, next, min_run);
                        graph.capacity[(i + j * width) * 4 + direction] = capacity;
                    }
                }
            }
        }
        graph
    }

    pub fn width(&self) -> usize {
        self.vertical.len()
    }

    pub fn height(&self) -> usize {
        self.horizontal.len()
    }

    pub fn hub_count(&self) -> usize {
        self.vertical.len() * self.horizontal.len()
    }

    pub fn position(&self, hub: usize) -> (usize, usize) {
        (hub % self.width(), hub / self.width())
    }

    /// Hub centre in rails: middles of its bands.
    pub fn center(&self, hub: usize) -> (i32, i32) {
        self.centers[hub]
    }

    /// Neighbouring hub in a direction, if any.
    pub fn neighbour(&self, hub: usize, direction: usize) -> Option<usize> {
        let (i, j) = self.position(hub);
        let (next_i, next_j) = (i as i32 + STEP_X[direction], j as i32 + STEP_Y[direction]);
        if next_i < 0
            || next_j < 0
            || next_i >= self.vertical.len() as i32
            || next_j >= self.horizontal.len() as i32
        {
            return None;
        }
        let next = next_i as usize + next_j as usize * self.width();
        (self.exists[hub] && self.exists[next]).then_some(next)
    }

    /// Hub on a node side: side 0 is right, 1 bottom, 2 left, 3 top.
    pub fn side_hub(&self, node: usize, side: usize) -> usize {
        self.side_hubs[node][side]
    }

    /// Band that a step in a direction from a hub runs along: vertical for steps down and up.
    pub fn lane_of_step(&self, hub: usize, direction: usize) -> Lane {
        let (i, j) = self.position(hub);
        if direction & 1 == 1 {
            self.vertical[i]
        } else {
            self.horizontal[j]
        }
    }

    /// Band rails that span the whole stretch between hub centres free of nodes, frame titles and
    /// frame side bands, minus a reserve for turning.
    fn lane_capacity(&self, grid: &RailGrid, from: usize, to: usize, min_run: i32) -> u16 {
        let (from_x, from_y) = self.center(from);
        let (to_x, to_y) = self.center(to);
        let vertical_step = from_x == to_x && self.position(from).0 == self.position(to).0;
        let (lane, span) = if vertical_step {
            (
                self.vertical[self.position(from).0],
                (from_y.min(to_y), from_y.max(to_y)),
            )
        } else {
            (
                self.horizontal[self.position(from).1],
                (from_x.min(to_x), from_x.max(to_x)),
            )
        };
        let band = if vertical_step {
            VERTICAL_FRAME_BAND
        } else {
            HORIZONTAL_FRAME_BAND
        };
        let free = (lane.from..=lane.to)
            .filter(|&rail| {
                (span.0..=span.1).all(|along| {
                    let (x, y) = if vertical_step {
                        (rail, along)
                    } else {
                        (along, rail)
                    };
                    grid.flags[grid.crossing_at(x, y)] & (BLOCKED | band) == 0
                })
            })
            .count() as i32;
        (free - (min_run - 1)).max(0) as u16
    }
}

/// Bands of one axis: a corridor before each column (row), the column interior, a corridor at the edge.
fn lanes(starts: &[i32], node_size: i32, extent: i32) -> Vec<Lane> {
    let mut out = Vec::with_capacity(starts.len() * 2 + 1);
    let mut corridor_from = 0;
    for &start in starts {
        out.push(Lane {
            from: corridor_from,
            to: start - 1,
        });
        out.push(Lane {
            from: start + 1,
            to: start + node_size - 1,
        });
        corridor_from = start + node_size + 1;
    }
    out.push(Lane {
        from: corridor_from,
        to: extent - 1,
    });
    out
}
