# Algorithm

How Genetic builds a diagram, stage by stage. File map — [`files.md`](files.md). All numbers — `assets/model.toml`, §9. Spec format and the commands of a diagram author — [`reference.md`](reference.md).

Pipeline: spec → graph → layout search (each candidate: grid → routes → labels → score) → compaction → pixel geometry → SVG.

## Terms

- **Rail** — layout grid step, 12 px. Everything before geometry is measured in rails.
- **Cell** — (row, column) slot of a node. Corridors between node columns and rows have their own rail counts.
- **Group** — routing unit on the grid: one relation, or all relations of a fan. A group occupies a segment as one line.
- **Genes** — what the search changes. Everything else is computed from genes.
- **Score** — sum of `metric × cost` terms from `[score.costs]`, lower is better. **Defect** — the share of a score term with named culprits; every term yields one, and defects drive the directed moves.
- **Lineage** — one composition (relative order of nodes by rows and columns): an initial layout and its descendants.

## 1. Input

- `spec.rs`: parse JSON, check references.
- `graph.rs`: container tree, strongly connected components (Tarjan), flow layers from main relations (all relations if none are main), fans. A fan is a block candidate if its targets differ, the shared node is not a target and all targets share a container.
- `sizes.rs`, `text.rs`: one node width per diagram — the smallest multiple of two rails that fits all names and three-line descriptions. Relation labels get up to three wrap variants (1, 2, 3 lines, balanced; a variant is kept only if narrower); the technology of a relation or a fan is always the bottom line. Corridor room and fan spine offsets use the most compact variant.

## 2. Genes (`genes.rs`)

Node cells; extra rails per corridor; routing strategy and seed; forbidden port sides per relation; split fans (routed relation by relation); flow kinds for `auto` flows; relations split at their source — the one gene no move changes: the routing chooses it (§4) and the layout that is kept takes it from its evaluation.

## 3. Search (`evolution.rs`)

1. **Seeding** (`placement.rs`): `initial_population` random layouts. Columns follow flow layers; column order is random or by neighbour barycentres with noise; empty cells are inserted at 15–60%; fan blocks stand as a column or a row; a share of layouts (`main_path_chance`, not for diagrams with flows) puts the longest chain of main relations in one row, first in its columns, with fans touching it split; a random part of temporary fans (relations of one node in one direction outside fans, `temporary_fan_chance`) stands as blocks too — only in this placement, routing and score never see them; containers are blocks of cells; a share of layouts (`compact_chance`, experimental, 0 by default) is compact — in every group, the diagram and each frame, neighbouring columns of layers are joined one under the other while the joined column is not higher than the square root of the group's cells times a random stretch (`compact_stretch`), and no empty cells are inserted: a long chain of layers then starts near a square instead of a strip; a layout with the main path in one row keeps a column per layer; in a share of layouts (`uniform_frames_chance`) sibling frames get one shape — a random one of the smallest that hold the largest of them (2 × 3, 3 × 2, …), the nodes of each laid into it in flow order; a frame with nested frames, or one whose fan block would fall apart, stays as built, and a placement the reshaping makes invalid is built again without it; flow chains are placed in order; a rigid group of strict flows stands as one ready block.
2. **Previous layout** (`previous.rs`, `--previous`): genes carried onto the new spec by names. Removed nodes vanish, kept nodes take their old cells, new nodes land near placed neighbours (free cell, else an inserted row or column). It always gets a lineage and then competes on equal terms.
3. **Lineages**: the best distinct seeds form `lineages` lineages; each keeps `members_per_lineage` best distinct members. Seeds are distinct by composition (`distinct_seed_compositions`; off — by the pair of composition and rounded score), so every lineage starts from its own composition and there may be fewer lineages than `lineages`.
4. **Generation**: `children_per_generation` children split between lineages; parents are members in turn. A child (`offspring`) answers `defects_per_parent` of the parent's defects with directed moves and, with their chances, makes random moves — see "Defects" and "Moves" below. Two more ways call the same moves each generation: the leaders' probe and chains — see "Ways to call a move".
5. **Evaluation** runs in parallel (`workers.rs`); results do not depend on the thread count. A child whose score without labels plus the smallest possible label contribution exceeds the worst member of a full lineage is cut off before labels.
6. **Selection**: a lineage keeps the best distinct of members and children. One composition with one rounded score and one set of `auto` flow kinds is one candidate: a child that only changed a flow kind is not its parent's duplicate, it stays next to the parent and the next move starts from it. Outside the leaders, a lineage dies after the grace period if it improved less than `min_improvement_share` over the window. Shares of dead lineages go to survivors.
   - **Twin rule.** A twin is a lineage whose best member has the composition of the best member of a better lineage. With `twins_lose_members` a twin loses only its members of compositions owned by better lineages and goes on from the best of the rest; it dies when nothing is left. For that a lineage keeps a reserve: the best candidates of compositions other than its best member's that did not fit among the members. The stagnation rule then judges a lineage by the score it goes on with. `twin_grace_generations` limits this to the first generations: after them a twin dies whole, so the shares of twins return to the leaders; 0 — no limit. With `twins_lose_members = false` a twin dies at once.
7. **Stop**: CPU budget of all threads, wall-clock fallback, evaluation limit, or `stop_after_stagnant_generations` of stagnation. `stagnation_of` says whose: `"lineages"` — no lineage alive improved its own best score, so the search goes on while a lineage behind the leader still goes down; `"best"` — the best score of the search did not change.
8. **Winner**: the best of the best members of `finalists` leading lineages.

### Defects (`defects.rs`, `score.rs`)

Every score term yields a defect: a penalty with named culprits — nodes, relations, containers, a fan. The penalty of a defect is its share of the term. Only the lower bound of area and rows for the spec and the best possible label penalty stay outside the defects (`Score::unattributed`); a test checks that defects and this remainder add up to the score.

One table, `DEFECTS`, maps score terms to defects and defects to moves. A row is a defect kind, sometimes with a case (`fan loose`): the score terms it covers, its culprits, one **main move** and **fallback moves**, each with the reason it is kept. The search, `genetic try --defects` and `genetic defects-table` read this one table; `genetic defects-table` prints it, `--json` adds the reasons.

| Score terms | Defect (case) | Main move | Fallbacks |
|---|---|---|---|
| `unrouted` | `unrouted` | `reroute orders` | `move_unit` of a culprit, `reroute rails+`, `reroute near` |
| `bends`, `detour`, `frameCrossing` | `complexRoute` | `move_unit` of a culprit | `reroute sides`, `reroute near` |
| `bends` | `step` | `move_unit` of a culprit | `reroute sides` |
| `crossings`, `junction`, `parallel` | `crossing` | `move_unit` of an end, every goal | `reroute near`, `place_fan` of an end's block |
| `direction` | `reverse` | `move_unit` of a culprit, every goal | `place_fan` of an end's block |
| `direction` | `direction` | `move_unit` of a culprit, every goal | — |
| `arrow` | `arrow` | `reroute sides` | `reroute near` |
| `sharedPort`, `parallelSharedPort`, `mixedPort` | `sharedPort` | `move_unit` of an end | `reroute sides` of any relation, `reroute near` |
| `splitMisaligned` | `splitMisaligned` | `reroute near` | `reroute sides` of any relation |
| `fan`, `fanComb`, `fanSides` | `fan` (block) | `place_fan` of the block | `move_unit` of the block |
| `fan`, `fanComb`, `fanSides`, `fanSplit` | `fan` (blockable) | `place_fan` beside the shared node | `place_fan line`, `move_unit` of a culprit |
| `fan`, `fanComb`, `fanSides` | `fan` (loose) | `place_fan line` | `move_unit` of a culprit, `reroute near`, `reroute fan-side` |
| `length` | `farFan` (block) | `place_fan` of the block | `move_unit` of the block |
| `length` | `farFan` (loose) | `move_unit` of a culprit | — |
| `length`, `sharedLength` | `length` | `move_unit` of a culprit | `place_fan` of an end's block, `compact` |
| `labelMissing` | `label` | `reroute rails+` | `reroute near`, `reroute sides`, `move_unit` of a culprit, `reroute orders` |
| `labels` | `labelPoor` | `move_unit` of a culprit | `reroute near`, `reroute rails+` |
| `fanLabelLeaf` | `fanLabelLeaf` | `reroute near` | `reroute rails+`, `reroute fan-side`, `move_unit` of a culprit |
| `frames`, `frameAlign`, `frameSize`, `flowSize`, `flowLine` | `frame` | `move_unit` of a container | `move_unit` of a node of the container |
| `containerEmpty`, `sparseLine`, `size` | `containerEmpty` | `move_unit` of a culprit | `compact` |
| `flowGap` | `flowGap` (containers) | `move_unit` of a container | `move_unit` of a culprit, `compact` |
| `flowGap` | `flowGap` (nodes) | `move_unit` of a culprit, every goal | `compact` |
| `area`, `rows`, `size`, `expansion` | `excessSpace` (rails) — the layout has added rails | `reroute rails-` | `compact`, `move_unit` of a culprit |
| `area`, `rows`, `size`, `expansion` | `excessSpace` | `compact` | `move_unit` of a culprit |

The defects `direction` (not to the left), `step` (one or two bends), `arrow`, `length` (per group of lines), `farFan` (a fan block lines away from its shared node: the rails between) and `excessSpace` (area, rows and size above the lower bound of the spec, added rails) exist only with `score.complete_defects`, on by default; without it these terms have no defect and `size` is a `containerEmpty` defect.

**Choice of a defect.** The search takes the `defects_considered` heaviest defects of the parent by penalty × kind weight and draws one by that weight, `defects_per_parent` times. `search.defect_weights` weighs the kinds: a missing kind weighs 1, weight 0 leaves the kind out. Defaults: `direction` 0.3, `length` 0.3, `excessSpace` 0.5 — these kinds are present in every layout and at weight 1 crowd out the rest.

**Choice of a move.** The search answers a defect with the main move of its row; with `search.unified.fallback_chance` it takes one of the row's fallbacks instead, the fallbacks sharing that chance equally. `fallback_chances` sets the chance of single rows by the row's name: a defect kind or a kind with its case (`fan loose`). A main move that gives no children gives way to a fallback. A row whose main move does not fit the layout shares the whole chance between its fallbacks. `genetic try --defects` prints the same choice: the defects in the search's order, the main move and the chance of every move, the best child of each.

A main move is chosen by the winners' paths, not by how often its children beat the parent: a move that changes the composition rarely beats the parent at once and still stands on the path to the best layout. With `GENETIC_STATS` `bench` prints the tally of the picked row moves (`picks`), the improvements of the best score and the winner's path of moves; `GENETIC_MAIN="<row>=<move>;…"` names the main move of rows for a debugging run.

### Moves (`mutations.rs`)

Moves are of two classes. A **directed** move answers a defect: it is the main move or a fallback of a table row and takes its target from the defect's culprits. A **random** move answers no defect and brings variety; its name starts with `random_`. A directed move is one procedure with modes; the mode is the second word of the operation name, and the search statistics keep the modes apart.

Directed moves:

- `move_unit` carries a unit — a node outside fan blocks and rigid groups, a whole fan block, a whole container or a whole rigid group of strict flows — into target cells; the nodes of the taken cells go to the cells the unit freed, by a chain: a displaced node goes to the old cell of the node that took its place. A node has five goals: `near` — a neighbouring cell; `line` — the row or column of a linked neighbour; `flow` — the cell before a target or after a source; `centre` — the neighbours' barycentre; `trade` — the cell of a node of the same container in the same row or column. A table row asks either for the first four goals or for every goal. The children are ranked by a rough estimate of the moved nodes' relations and the best stay. A fan block, a container and a rigid group shift by a cell. A node of a fan block moves as its block, a node of a rigid group — as its group; a displaced node is never a node of a rigid group. A shifted fan block is repaired for flow order; relations of nodes displaced by a container are routed anew. Operation names are `move_unit <goal> node|fan|container|group …`; a group is named by its first node.
- `reroute` keeps the cells and routes relations anew under a restriction: `near` — the defect's relations and those running next to or crossing them; `sides` — a relation with its exit side, entry side or both forbidden; `fan-side` — the branches of a fan with every side forbidden but one; `rails+` — more rails in a corridor next to the defect's nodes; `rails-` — fewer added rails in a corridor; `orders` (`search.unified.reroute_orders`) — every relation anew in each of the other routing orders: a relation routed earlier may take the port or the room another one needs, and another order lets that one go first. One more mode, `edges` — given relations with another seed and order — is the baseline of `genetic try --op reroute`; the search does not call it.
- `place_fan` puts the members of a fan as a block beside the shared node (`right`, `left`, `below`, `above`) or into the block's own cells in reverse order (`reverse`), and the fan is no longer split; `line` lines the members up in one column or row and leaves the fan as it is. The search never splits a fan: split fans come only from seeding.
- `compact` moves a set of units — nodes outside fan blocks and whole fan blocks — one cell towards a side, the unit nearest to the side first. The layout never grows. The scope names the set: `empty` — no unit, empty rows and columns disappear; `all` — every unit, repeating the step into free cells while there are any; `outer` — the units of the outermost line opposite the side, each must leave it and may take the nearest cell across; `unit` — one unit, one step. In the `outer` and `unit` scopes a cell taken by a node outside the set is freed by a chain: that node moves one cell further, up to `compact_chain_depth` nodes deep; a variant with free cells only is tried too. With `compact_reroute_near` relations passing next to the moved nodes are routed anew. As the answer to a defect `compact` has no random choice: it gives `empty` and `all` from all four sides, a layout gets each compaction once — after that the row's other moves are drawn — and of the compactions of one parent only the best child stays. A layout with no defects is compacted the same way.

Random moves:

- `random_move` — `move_unit` of a random node to the goals `near`, `line`, `flow`, `centre` (`random_move_chance`).
- `random_swap_containers` — two whole containers of one parent swap places; it jumps over the pit where one container would have to drive through the other.
- `random_flow_kind` — another kind of an `auto` flow.
- `random_compact` — the `outer` scope of `compact` on a random side: the outermost line goes inward (`random_compact_chance`).

The settings `random_swap_containers` and `random_flow_kind` say how the move is called: `off` — never, `chance` — a child of any parent makes it with the move's chance (`…_chance`). A diagram with nothing to swap or no `auto` flow does not roll the chance.

Ways to call a move, besides one child of one parent:

- **Leaders' probe.** Each generation the best member of each of the `leaders` leading lineages tries every unit one cell left and up into free cells — the `unit` scope of `compact` — and all these children enter the lineage: an obvious improving shift does not depend on chance.
- **Chains.** The best members of `chain_leaders` leading lineages start chains: a variable-depth descent of `chain_depth` steps. The first step fixes a defect picked by weight; every next step fixes the defect that grew most against the start — the damage of the previous step. A step answers its defect as a child does: the main move of the row or a fallback. Each step keeps a beam of `chain_beam` best layouts, worse ones included, so a chain can pass through a worse layout to a better one; the best layout met on the way joins the lineage if it beats the start.

One experimental part, off by default. It is kept under its setting; the default value gives the scores without it.

- `compact outer` from a defect (`search.unified.compact_outer`) is one more fallback of `containerEmpty`: the outermost line of the layout on which the defect's frame has both a node and an empty cell goes inward, with a chain and by free cells — the `outer` scope of `compact`, the side named by the defect instead of chance. Each variant is given as `compact` leaves it and with every relation routed anew in each routing order: the order kept from the wider layout may lose a label on the narrower one. The compaction memory covers it: a layout gets each of these children once.

Every move returns only valid children. A child that breaks flow order is repaired (see §6) and reroutes all relations.

## 4. Candidate evaluation (`evaluation.rs`)

1. **Fan blocks** (`fans.rs`): orientation, target side facing the shared node, spine offset; corridor room for spines and labels. With `score.costs.fan_label_leaf` above 0 (30 by default) the corridor of a block whose fan has a shared label to draw also keeps room for that label on the root, between the shared node and the spine (`root_room_for_label`).
2. **Grid** (`grid.rs`): columns and rows cover the cells of the nodes and of the container rectangles. Corridor width = max(gap, frame room, spine and label room) + extra rails: a rail the search adds always widens the corridor (`routing.extra_rails_over_room`; without it the width is max(gap + extra rails, frame room, spine and label room), and an added rail changes nothing while the room is wider than the gap). Crossing flags: `BLOCKED` (node, frame title, frame corner), `HORIZONTAL_FRAME_BAND`, `VERTICAL_FRAME_BAND`. One port per node side, in the middle, with a straight piece of `port_straight_rails`.
3. **Order** (`routing_order`): by gene strategy — main first, fans first, long first, by node degree or random. Relations of a fan go together, farthest target first.
4. **Inheritance**: if the grid matches the parent's, hub paths of untouched relations are reused (`HubPath::rebind`); rail placement is always redone. A fan block never inherits. Once a move routes one relation of a block anew, every relation of the block's shared node and of its targets is routed anew too: a path kept from the parent would otherwise sit in the port the block's trunk needs now.
5. **Hub routing**:
   - `hubs.rs`: bands are corridors and column/row interiors; a hub is a band crossing outside nodes; edge capacity = rails spanning the whole stretch minus `min_run − 1`.
   - `hub_paths.rs`: Dijkstra over (hub, direction) from source side hubs to target side hubs; cost = length + bends with their growth (the bend count is part of the state) + entry arrow, with the score costs, weighted by importance. An edge full for foreign groups is closed.
   - `rails.rs`: the path is cut into straight pieces; end pieces lie on port lines, a middle piece picks one of up to 12 rails near the band middle. Of equal rails it takes the one nearer to the side the next piece turns to. With `routing.split_at_source` a layout that lost a label of a relation sharing its exit with other labelled relations is routed once more: those relations take, for their first turn, the rail nearer to the source when the path goes on in the direction it left the port, so past an early split each keeps a piece of its own for its label. The cheaper of the two routings stays. The relations split this way are a gene, `split_at_source`: the kept layout takes the set from its evaluation, a child has it from its parent, the layout file keeps it with the other genes, and `--previous` carries it onto a changed spec by relation. So the genes alone, without the saved routes, are routed with the same set. A layout file written before the set was a gene names these relations in `routing.split_at_source`; it is read from there.
   - On failure the offending edge is closed and the next path is tried, up to `routing.hub_paths`; then once more without forbidden sides — except for a relation of a strict fan, whose sides are fixed (§6).
   - A fan block: the trunk is a hub path to the hub at the spine; spine and branches are fixed geometry (`route_fan_block`).
6. **Router rules** (`router.rs`): a segment belongs to one group, except the shared exit or entry of one port; the router prices steps, bends, crossings, entry arrows and shared ports with `[score.costs]`; a step along the own fan trunk or along a line of another relation of the same port costs one rail; turns only on free crossings (or the shared crossing of the own port); no straight pass through a foreign turn; no running along a frame band, crossing it only straight; no passing through nodes, frame titles or foreign port pieces; inner segments at least `min_run`. Once split from a shared path, a relation never rejoins it; entry and exit at one port are forbidden.
7. **Forks** (`realign_splits`): when two relations of one port turn off a shared segment in the same cell on neighbouring rails, the straight one moves its turn onto the fork rail, else the neighbour moves.
8. **Labels** (`labels.rs`): candidates above, below or beside route pieces at the start, middle and end, per wrap variant; each extra line costs `extra_line`. A foreign line closer than `ambiguity_distance` costs `ambiguity`; with `labels.ambiguity_per_line` relations of one port that share a segment are one line, and their segment on the line of the label's own relation is not foreign. Assign labels with the fewest candidates first, then repair by swapping with one neighbour. A fan's shared label sits on the root when it has a place there: the root is the path all relations of the fan share, from the shared node's port to the first branch. With `score.costs.fan_label_leaf` above 0 (30 by default) the root's straight pieces give candidates as whole pieces and are tried first; a shared label off the root — on the spine past the first branch or on a leaf — costs the fixed `fan_label_leaf` (term `fanLabelLeaf`, defect `fanLabelLeaf`, main move — the relations at the root routed again together); a fan without a root — its relations leave the shared node on several sides — and a split fan pay nothing, so a slightly longer root with the label on it wins. With 0 the term and the `fanLabelLeaf` defect do not appear: the label takes the piece with the lowest label penalty, and the root, cut at the end of the port's straight piece, rarely holds it. Only the shared label is priced: a label of a single relation of the fan sits on that relation's own branch. A shared label that no relation can carry — every relation of the fan has its own — is not drawn; with the price above 0 it is not placed either.
9. **Score** (`score.rs`): `score_routing` computes everything except labels — this is the lower bound for cut-off; `finish_score` inserts label terms. Terms: unrouted relations, length (a segment shared by several relations once, with the largest importance factor; each further group adds `shared_length`), bends with growing cost, detours, extra frame crossings, line crossings, parallel lines (`corridor_rails`, term `parallel`: a corridor between two columns or two rows pays, in every cell along it, for each rail beyond the first that its lines occupy side by side there — lines side by side along the whole corridor pay more than over one cell; lines of one trunk share a rail and count once), junctions (lines of several relations meet at a crossing from all four sides and one turns there — `junction`; with `score.junction_of_one_node` also when all of them enter one node or leave one node, the lines of one fan on its spine excepted), direction against the flow (by block cells: a target to the left — `reverse`, above in the same column — `upward`, right and above — `rising`; for a main relation below in the same column — `same_column`, right and below — `falling`; a secondary relation pays the upward costs times `secondary_against_flow`), arrows not pointing right, shared ports (`shared_port`, and `parallel_shared_port` for relations of one pair of nodes; entry and exit at one port — `mixed_port`), forks on neighbouring rails, split fans and fan shape, labels and missing labels, close frames, empty cells in frames, sparse lines (`sparse_line`, term `sparseLine`: a column or a row that holds no node of a main relation, no flow item and no node of a fan — its shared node or one of its ends — pays for each of its empty cells beyond `sparse_line_free`; a cell inside a frame is not counted — it is paid as an empty cell of the frame; the price equals `container_empty`, so a hole next to a hanging node costs as a hole in a frame, and with two free cells a lone node in a diagram three cells high pays nothing), sibling frames off one line (`frame_align`: each of the four borders of a frame should lie on the line of the same border of some sibling, wherever the sibling stands; the frame pays for each border on no such line — frames of one extent side by side or one above the other share two borders, and a size that shares no border earns nothing; the size difference of sibling frames, `frame_size`, and close sides of frames, `frame_collision` and `frame_bottom_shared`, are priced at 0: the grid keeps frames apart and `genetic check` verifies it), flow container size difference, flow containers off one line (`flow_line`, term `flowLine`: neighbouring containers of one flow start on one row when they stand side by side and on one column when one stands below the other; per pair that does not), flow gaps, area, column and row count, added rails. Main relations weigh `primary_multiplier` times more. Among the frame terms a border off the line (`frame_align`, 20) costs a little more than an empty cell inside a frame (`container_empty`, 16) and less than an empty cell with the row it adds: a frame is not stretched by a hole to reach a line of a sibling. An empty cell is still dearer than a detour of one secondary relation.

## 5. After the search (`pipeline.rs`)

1. Write `-layout.json`: genes, score, search stats, `routing` (grid, routes, hub paths of the winner), `ids`.
2. Draw: evaluate the winner with its saved routes → compaction (`compaction.rs`: tightest frame padding that does not obstruct routes, remove rails holding nothing needed; a label along a piece moves to the centre of the compacted piece without touching nodes or other labels) → pixel geometry (`geometry.rs`) → SVG (`svg.rs`).
3. `redraw` evaluates the saved genes with the saved paths and routes and repeats the same picture.

## 6. Flows (`flows.rs`)

- An item is a node (one cell) or a container (the rectangle of its nodes' cells). Order is part of validity: `placement_is_valid` rejects a placement with an item out of place.
- Seeding places consecutive flow items that are blocks of one group as a chain, each in the allowed band after the previous one. Items at different nesting levels are placed normally and ordered by repair. A fan whose targets are flow items is not a block.
- Repair moves an offending item into the band right after the previous one, freeing it by inserting empty rows or columns. Insertion is monotonic and keeps other relations intact. An unrepairable seed is dropped.
- `auto` is the gene `flow_kinds`: random at seeding, changed by the `random_flow_kind` move; the score picks the best kind.
- Size: without `same_size`, `flow_size` per cell of size difference (left-to-right — height, top-to-bottom — width, else both). With `same_size`, rectangles stretch to a common size and take part in validity, grid, frames and compaction; ancestors grow with them. In `left-to-right` and `top-to-bottom` the rectangles share a band inside the cells of their nodes; in the other kinds each grows right and down from its top-left corner and may end past the last node — the grid then gets columns and rows that hold no node.
- Gap: `flow_gap` × gap², where gap = empty cells along the flow axis + offset across it.

### Strict flows and rigid groups

- The kinds `column` and `row` are strict: the next item stands in the next cell of the line. Their items are nodes of one container.
- **Unfolding** (`unfold_strict`) runs when the spec is read. Strict flows that share items form a group. The root of a group is a flow whose first item belongs to no other strict flow; among such flows — or among all, when there is none — the one from whose items the most other flows start; then the first in spec order. The root lays its items from cell (0, 0). Then, again and again, the next flow is the first one in spec order whose first item already has a cell — a child hanging on its parent — and only when there is none, the first one with any item placed; it lays its items from that item along its line. The result is the row and column of every node relative to the top-left corner of the group (`DiagramGraph::rigid_groups`, `rigid_of_node`). The cells do not depend on the order of unfolding; the order decides which flow an error names.
- Unfolding errors stop the run: a cycle of rows or of columns, an item that gets two different cells, two items in one cell — the last two only in a group that is not a tree. A row and a column crossing in a shared item, and a closed grid, are valid.
- **Spreading** (`unfold_tree`). The unfolding above puts every item into the next cell of its line. When such cells collide — an item gets two cells, or two items get one — and the flows of the group form a tree, the group is laid again, bottom-up. The flows form a tree when no item follows another item in two flows and exactly one item follows none: the root. The body of an item is the item with the flows that start from it, and its size is the rectangle of the body. A flow lays the bodies of its items one after another along its line: the next item stands right after the rectangle of the previous one. From one item at most one row and one column start. One of the two hangs on the item, its second item in the next cell; the other is the level of the item and steps past the rectangle of the hanging one. The flow that hangs is the one of the kind the item came by; at the root, where no flow leads to the item, the flow written first is the level. A group that is not a tree keeps the error of the tight unfolding. Two flows of one kind from one item and a flow from the middle of a flow of its kind are errors of their own. A group whose tight cells do not collide is never spread: its cells are those of the tight unfolding.
- The cell of every item along the line of its strict flow, counted from the first item, is kept with the flow (`Flow::offsets`): 0, 1, 2, … for a tight flow, with larger steps where the flow gives way.
- Validity: the order check of a strict flow demands the exact cell step between its placed items — the difference of their offsets — so a valid layout holds every rigid group in its relative cells; the group may stand anywhere as a whole. The room a strict flow leaves for lower flows is not a flow gap: `flow_gap` counts the soft kinds only.
- Seeding puts a rigid group into the layout as one ready block; free nodes and other flows are placed around it as before. A frame with a rigid group is not reshaped.
- The rigid group is a unit of movement. `move_unit` shifts the whole group by a cell, and a move aimed at one of its nodes becomes a move of the group. No move takes a single node of a group: it is not a target of `trade`, not displaced by another unit, not pushed by a compaction chain. `compact` moves the group as one unit. A fan with a target in a rigid group is not blockable, and `place_fan` leaves it alone. The kind of a strict flow never changes: `random_flow_kind` touches `auto` flows only.
- **Strict fans** (`DiagramGraph::strict_fans`): the relations that leave one node for two or more items of one strict flow, or enter it from two or more (`routing.strict_one_way`; without it — in either direction, and a chain through a node along a strict flow is a fan too); a relation joins the first such flow in spec order. With `routing.strict_sides` (on by default) a strict fan is routed by fixed sides (`strict_fan_sides`). The trunk runs along the line of the flow, to the left of a column or above a row. A node on the line itself — in the column of a column, in the row of a row — leaves by the trunk's side, and the items are entered from it. A node before the line faces it: it leaves by the right or the bottom side. A node past the line leaves by the left or the top side, and the items turn to it: they are entered from the right or from the bottom. The sides depend on the cells of the layout, so a free node that moves across the line turns its fan. Three things make the trunk possible. The relations of a strict fan are one group of lines (`join_strict_fans`), so they share segments and fork as the relations of a fan do. The corridor the items face holds the straight pieces of the ports on both its sides and one rail between them (`strict_trunk_needs`). A port whose straight piece holds only lines of the fan's own group stays open to the fan: the trunk turns where the port of the next item begins. The fixed sides outrank the sides the search forbids, and there is no second try by other sides: a relation that does not fit stays unrouted. `routing.strict_sides = false` routes these relations as any other and gives the scores without the rule.
- Repair puts a broken group back as a whole: its first node keeps its cell, the group stands in empty columns inserted at its left edge. A soft flow repair that moves a node of a group moves the whole group. With the moves above the search itself never breaks a group; repair serves the layouts that come from outside, `--previous` and `try --put`.

## 7. Determinism

Same seed and evaluation limit → same result on any machine and thread count. `BTreeMap` is used where ties must break the same way. With a time budget the number of generations depends on machine speed.

## 8. Known limitations

1. The score depends on history: a child reuses the parent's hub paths, so the same genes evaluated from scratch may route differently. `redraw` is exact only thanks to the paths saved in `-layout.json`.
2. Hub edge capacity is coarse (per stretch between hub centres, in groups), so rail placement fails often on dense diagrams and triggers new path searches.
3. At most 12 rails per piece near the band middle are tried.
4. The hub path heuristic is weak: on large diagrams the search expands most of the graph.
5. Forks are fixed after routing and depend on relation order.
6. Labels are placed after routes; routes know about labels only through corridor room, so labels can be lost on dense diagrams.
7. `finalists` only picks the best of the leaders' best members; it does not re-evaluate them.
8. The hub graph and grid are rebuilt for every candidate even when the grid equals the parent's.
9. A fan block has one port per target — the middle of the side facing the spine, or the first one — and is routed all at once. A single relation routed before the block may lay its first turn on the rail next to a target, through the straight piece of that port: the port is closed, the whole block fails and its relations stay unrouted. Nothing is tried instead: no other port, no relation-by-relation routing, no second routing with the split at the source — that one is started only by a lost label of a single relation.

## 9. The model file (`assets/model.toml`)

The model file is the engine's own tuning: it is for people who develop the engine, not for people who draw diagrams. A diagram author changes the spec, the node types and the brands — see [`reference.md`](reference.md).

`assets/model.toml` holds every number of the engine with comments: search, initial placement, score, router, labels, sizes, compaction, rendering. It is embedded at build time. `--settings <file>` overrides only the keys it names; an unknown key stops the run.

Costs live in two tables. `[score.costs]` prices the picture and compares layouts. The router prices a route with the same `[score.costs]`: length, bends with their growth, crossings, arrows, shared ports; it has no costs of its own. `[labels.costs]` prices label places. Every behaviour is tuned by costs alone: for example, `score.costs.shared_port = 60`, `score.costs.shared_length = 1` and `placement.temporary_fan_chance = 0` give back separate lines with a penalty at a shared port; `search.chain_depth = 0` and `placement.main_path_chance = 0` turn off chains and the main path seeding. `score.costs.upward = 40` makes a main relation to a block above in the same column cost as much as one to a block below. `rising`, `falling`, `frame_align`, `frame_size` and `score.secondary_against_flow` set to 0 turn off the flow and frame refinements. `score.frame_align_by` is a temporary switch of what `frame_align` counts: `"borders"` is the count above, `"pairs"` is the other candidate — a pair of sibling frames one above the other pays for each left and right border off the line, a pair side by side for each top and bottom one, and a pair that shares no row and no column pays nothing, so a frame moved aside diagonally gets cheaper without getting aligned. One of the two will stay and the switch will be removed. Sibling frames of one size matter more than tight frames: `score.costs.frame_size` (40 per cell of width or height difference) outweighs `score.costs.container_empty` (16 per empty cell inside a frame), and `placement.uniform_frames_chance` (0.7) is the share of initial layouts where sibling frames start with one common shape; 0 turns that seeding off.

```toml
[render]
legend_title = "Key"
```

### Render settings

`render.label_background` sets the background plate under frame titles and relation labels. A plate has the canvas colour and hides what lies under the text.

| Value | Plates |
|---|---|
| `"auto"` | Default. A relation label gets a plate only where it lies over something: a relation line (its own included), a frame border, a node, another relation label or a frame title. Frame titles get none. |
| `"always"` | Every frame title and relation label. |
| `"never"` | None. |

`render.label_overlap_margin_pixels` is the room around a relation label that still counts as lying over in `"auto"`. A label without a plate keeps an invisible rectangle of the same size, so hover highlighting and links work over the same area in every mode. The setting changes the picture only: the score and the layout do not depend on it.

`render.container_fill_opacity` (default `0.3`) is the share of opacity a typed container keeps of its type's node fill: `1` fills the frame like a node, `0` leaves it empty. Each theme uses its own colours of the type. Nested typed frames add up, so every level stays visible. Node colours do not depend on the frames around them: every node has an opaque plate under its fill.

### Search settings

The search is driven by defects; the mechanism is described in §3.

| Setting | Meaning |
|---|---|
| `search.defects_considered`, `search.defects_per_parent` | How many of the parent's heaviest defects are considered and how many one child answers. |
| `[search.defect_weights]` | Weight of a defect kind in the choice of a defect, as `kind = weight`; a missing kind weighs 1, 0 leaves the kind out. Kind names — `genetic defects-table`. |
| `search.unified.fallback_chance`, `fallback_chances` | A defect is answered with the main move of its table row; with this chance — with one of the row's fallbacks. `fallback_chances` sets the chance of single rows: `{ "fan loose" = 0.5, crossing = 0.3 }`. |
| `score.complete_defects` | Every score term yields a defect. `false` leaves only the rows without the `[complete_defects]` mark in `genetic defects-table`. |
| `search.random_move_chance`, `search.random_compact_chance` | Chances of the random moves `random_move` and `random_compact`; 0 — off. |
| `search.random_swap_containers`, `search.random_flow_kind` with `…_chance` | How the random move is called: `"off"` or `"chance"`. |
| `search.leaders` | Leading lineages; the best member of each tries every unit one cell left and up each generation. |
| `search.chain_depth`, `chain_beam`, `chain_leaders` | Chains of defect moves for the leaders; `chain_depth = 0` — off. |
| `search.compact_chain_depth`, `compact_reroute_near` | The `compact` move: how deep an occupied cell is freed by a chain; whether relations next to the moved nodes are routed anew. |
| `search.twins_lose_members`, `twin_grace_generations` | Twin rule: a lineage whose best member repeats the composition of a better lineage loses only those members during the first generations instead of dying whole. |
| `search.distinct_seed_compositions` | Initial lineages are the best layouts of distinct compositions. |

Experimental settings, off by default — the default value gives the scores without the feature: `search.unified.compact_outer`.

### Fan label

A shared label off the root costs `score.costs.fan_label_leaf` (30 by default) when the fan has a root — not when its relations leave the shared node on several sides, and not for a split fan; with 0 the label takes the piece of the fan's lines with the lowest label penalty.

## 10. Developer commands

Commands for work on the engine itself. Drawing a diagram needs none of them: the commands of a diagram author are in [`reference.md`](reference.md).

| Command | What it does |
|---|---|
| `genetic check <specs…> [--placements N] [--placements-only] [--layout <file>] [--search] [--json] [--settings <toml>] [--home <dir>]` | Self-check of the engine on the specs: initial placements of seeds 1…N (39 by default) keep the flows and the rigid groups, routes are orthogonal and end on node sides, defects add up to the score, every move keeps the placement valid. `--placements-only` stops after the placements. `--layout` adds a saved layout of the single spec to the score check. `--search` runs short searches: the winner does not depend on the cut-off or on the thread count, and its geometry is sound. `--json` prints the report: valid placements, rigid groups, broken invariants. The exit code is non-zero when an invariant is broken — that is a bug of the engine, not of the spec. |
| `genetic bench <specs…> [--seeds 1,2,3] [--evaluations N \| --timeout <s>] [--threads N] [--settings <toml>] [--json <file>]` | Score, evaluations and time per spec and seed. |
| `genetic defects-table [--json]` | The defect table: score terms, the defect each yields, its main move and fallback moves; `--json` adds the culprits, the reason of every move and `fallback_chance` of every row. |
| `genetic try <spec> [--layout <file>] [--split <fan>…] (--op <move> [--target <id>…] \| --put <node>=<row>,<column>… [--fresh] \| --defects) [--variant <name>]` | One move on a layout without a search: prints every variant with its score, writes the best one. Without `--layout` the move starts from the initial placement of seed 1 with no split fan; `--split <fan>` splits a fan before the move. Moves of `--op`: `move-unit`, `reroute`, `place-fan`, `compact`, `swap-containers`, `flow-kind`. `--op move-unit` takes the unit kind and its id as targets — `node <node>`, `fan <fan>`, `container <container>`, `group <node>` (the rigid group of strict flows the node stands in) — and for a node an optional third target, the goals: `cells` (near, line, flow, centre) or `trade`; without it — every goal. `--op reroute` without targets routes every relation anew; with targets the first is the restriction and the second its object: `edges <relation>`, `near <relation>`, `sides <relation>`, `fan-side <fan>`, `rails+ <node>`, `rails-`. `--op place-fan --target <fan>` gives every place of the fan. `--op compact` without targets gives every scope from every side and every unit; with targets the first is the scope — `empty`, `outer <side>`, `all <side>`, `unit <node> <side>` — and the side is `right`, `down`, `left` or `up`: the side the units move towards. `--op swap-containers` and `--op flow-kind` are the random moves of the search. `--put` puts nodes into cells; with `--fresh` every relation is routed anew, not only those of the moved nodes. `--defects` is the search's own choice: it prints the layout's defects in the search's order with their table rows, every move that fits them with its chance, and the best child of each move; `--defects --variant "<row>\|<move>"` keeps the best child of that move for the heaviest defect of the row. `--variant` with `--op` keeps only the variants whose operation name is the given text or starts with it and a space. |

`--settings <toml>` on any command lays a file over the model file for one run: a trial of new numbers without a rebuild.
