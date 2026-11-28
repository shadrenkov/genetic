//! The messages about a spec — warnings, advice, notes — each one indented line of the error output. `draw` holds
//! them while it draws a spec and prints them under the result line of that spec, or above the error that stopped it,
//! so that in a run of several specs every message stands with its owner. Every other command prints each at once.
//!
//! The advice: the picture is drawn as asked, yet it likely does not say what the author meant. Every piece speaks of
//! the engine's own elements and of what the reader sees, names its element and says what to do. Advice never stops a
//! command, and each check stays silent when in doubt. A Gantt chart gets none: its elements are not those the checks
//! speak of.

use crate::hashing::{HashMap, HashSet};
use crate::sequence::{Activations, Bar, BarKind};
use crate::spec::{DiagramSpec, SpecFan, SpecRelation, Switch};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

/// The most levels of typed containers one inside another: deeper, their fills add up and fade.
const TYPED_LEVELS_MAX: usize = 2;

/// The messages held for the spec being drawn; None — nothing is held and each is printed at once.
static HELD: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// A message of the spec: `warning: …`, `advice: …`, `note: …`.
pub fn say(text: String) {
    let mut held = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match held.as_mut() {
        Some(messages) => messages.push(text),
        None => eprintln!("  {text}"),
    }
}

/// From now on the messages are held until `release`.
pub fn hold() {
    *HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Vec::new());
}

/// Prints the messages held, in the order they came, and prints the next ones at once.
pub fn release() {
    let held = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    for text in held.into_iter().flatten() {
        eprintln!("  {text}");
    }
}

/// Runs `work` with its messages dropped: they belong to a picture that is never drawn — the geometry `check`
/// builds on its way. What was held before stays held.
pub fn muted<T>(work: impl FnOnce() -> T) -> T {
    let before = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).replace(Vec::new());
    let result = work();
    *HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = before;
    result
}

/// Every piece of advice of a spec, each a text that starts with its element.
pub fn advice(spec: &DiagramSpec) -> Vec<String> {
    if spec.is_gantt() {
        return Vec::new();
    }
    let checks: [fn(&DiagramSpec) -> Vec<String>; 9] = [
        unseen_signals,
        hidden_fan_labels,
        idle_marks,
        fading_containers,
        repeating_descriptions,
        numbered_in_part,
        shared_numbers,
        needless_frames,
        repeated_fan_signals,
    ];
    checks.iter().flat_map(|check| check(spec)).collect()
}

/// A text that is there and not blank.
fn given(text: &Option<String>) -> Option<&str> {
    text.as_deref().map(str::trim).filter(|text| !text.is_empty())
}

/// The element of one relation or of several: `relation a`, `relations a, b`.
fn relations_named(ids: &[String]) -> String {
    match ids {
        [one] => format!("relation {one}"),
        _ => format!("relations {}", ids.join(", ")),
    }
}

/// The fans of an architecture with their relations, in the order of `fans`: a fan of fewer than two relations is
/// drawn as plain lines and is left out.
fn fans_of(spec: &DiagramSpec) -> Vec<(&SpecFan, Vec<usize>)> {
    if spec.is_sequence() {
        return Vec::new();
    }
    let members = |fan: &SpecFan| (0..spec.relations.len()).filter(|&at| spec.relations[at].fan.as_ref() == Some(&fan.id)).collect::<Vec<_>>();
    spec.fans.iter().map(|fan| (fan, members(fan))).filter(|(_, relations)| relations.len() > 1).collect()
}

/// 1. The words of `signal` and `reply` ride the moving dots: with the animation off nothing moves and they are not
/// seen. One piece for the diagram, naming every relation that carries them.
fn unseen_signals(spec: &DiagramSpec) -> Vec<String> {
    if spec.style.animation == Switch::On {
        return Vec::new();
    }
    let carrying = |relation: &SpecRelation| relation.signal.is_some() || relation.reply.is_some();
    let ids: Vec<String> = (0..spec.relations.len()).filter(|&at| carrying(&spec.relations[at])).map(|at| spec.relation_id(at)).collect();
    if ids.is_empty() {
        return Vec::new();
    }
    vec![format!(
        "{}: signal and reply are shown only with \"animation\": \"on\" in style, and it is off — the words are not seen; turn the animation on or drop them",
        relations_named(&ids)
    )]
}

/// 2. The shared label of a fan is drawn on a relation without a label of its own: when every relation has its own
/// label or technology, the shared one is never seen.
fn hidden_fan_labels(spec: &DiagramSpec) -> Vec<String> {
    let mut advice = Vec::new();
    for (fan, relations) in fans_of(spec) {
        let own = |at: usize| match (given(&spec.relations[at].label), given(&spec.relations[at].technology)) {
            (Some(_), Some(_)) => Some("label and technology"),
            (Some(_), None) => Some("label"),
            (None, Some(_)) => Some("technology"),
            (None, None) => None,
        };
        if (given(&fan.label).is_none() && given(&fan.technology).is_none()) || relations.iter().any(|&at| own(at).is_none()) {
            continue;
        }
        let owners: Vec<String> = relations.iter().map(|&at| format!("{}: {}", spec.relation_id(at), own(at).unwrap_or_default())).collect();
        advice.push(format!(
            "fan {}: the shared label is not drawn — every relation has its own label or technology ({}); drop them from the relations or the shared label from the fan",
            fan.id,
            owners.join(", ")
        ));
    }
    advice
}

/// The bars of a sequence as they are drawn: every bar, and the bars the two ends of every arrow attach to, in an
/// order that does not depend on how they were found.
fn drawn_bars(found: &Activations) -> (Vec<(usize, usize, usize, usize, BarKind)>, Vec<[Option<(usize, usize, usize)>; 2]>) {
    let key = |bar: &Bar| (bar.node, bar.first, bar.last, bar.depth, bar.kind);
    let mut bars: Vec<_> = found.bars.iter().map(key).collect();
    bars.sort_by_key(|&(node, first, last, depth, _)| (node, first, last, depth));
    let end = |bar: Option<usize>| bar.map(|bar| (found.bars[bar].node, found.bars[bar].first, found.bars[bar].depth));
    (bars, found.ends.iter().map(|ends| [end(ends[0]), end(ends[1])]).collect())
}

/// 3. A mark of a sequence that changes no bar: the bars and the ends of the arrows come out the same without it. A
/// `deactivate` with nothing to close has a warning of its own; with the bars off no mark is judged.
fn idle_marks(spec: &DiagramSpec) -> Vec<String> {
    if !spec.is_sequence() || spec.style.activations == crate::spec::Activations::Off {
        return Vec::new();
    }
    let arrows = crate::sequence::arrows_of(spec);
    let found = crate::sequence::activations(&arrows, spec.style.activations);
    let drawn = drawn_bars(&found);
    let mut advice = Vec::new();
    for (at, arrow) in arrows.iter().enumerate() {
        let marks = [("activate", arrow.activate), ("deactivate", arrow.deactivate.filter(|_| !found.unclosed.contains(&at)))];
        for (mark, value) in marks {
            let Some(value) = value else { continue };
            let mut without = arrows.clone();
            match mark {
                "activate" => without[at].activate = None,
                _ => without[at].deactivate = None,
            }
            if drawn_bars(&crate::sequence::activations(&without, spec.style.activations)) == drawn {
                advice.push(format!(
                    "relation {}: \"{mark}\": {value} changes no bar — the bars come out the same without it; drop the mark",
                    spec.relation_id(at)
                ));
            }
        }
    }
    advice
}

/// The containers a reader sees as frames around nodes: not the cells of a grid, not the blocks of steps of a
/// sequence.
fn node_frames(spec: &DiagramSpec) -> impl Iterator<Item = &crate::spec::SpecContainer> {
    let depth = spec.containers.len();
    spec.containers.iter().filter(move |container| container.area.is_none() && !crate::spec::container_places(spec, &container.id, depth).is_empty())
}

/// 4. Typed containers one inside another: each lays its pale fill over the one around it, and past two levels the
/// fills add up and fade. Named once, at the level that is one too many.
fn fading_containers(spec: &DiagramSpec) -> Vec<String> {
    let parent_of = spec.parent_container_of();
    let typed: HashSet<&str> = node_frames(spec).filter(|container| container.container_type.is_some()).map(|container| container.id.as_str()).collect();
    let mut advice = Vec::new();
    for container in node_frames(spec).filter(|container| typed.contains(container.id.as_str())) {
        let mut chain = vec![container.id.as_str()];
        let mut at = container.id.as_str();
        while let Some(parent) = parent_of.get(at) {
            at = parent;
            if typed.contains(at) {
                chain.push(at);
            }
        }
        if chain.len() == TYPED_LEVELS_MAX + 1 {
            chain.reverse();
            advice.push(format!(
                "container {}: containers {} lie one inside another and each has a type — their fills add up and fade; leave the type on {TYPED_LEVELS_MAX} levels at most",
                container.id,
                chain.join(", ")
            ));
        }
    }
    advice
}

/// The words of a text in lower case: runs of letters and digits.
fn words(text: &str) -> Vec<String> {
    text.split(|letter: char| !letter.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_lowercase).collect()
}

/// A text in lower case without spaces.
fn squeezed(text: &str) -> String {
    text.chars().filter(|letter| !letter.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// 5. A description that says nothing new: equal to the name or the technology, case and spaces aside, or made only
/// of their words.
fn repeating_descriptions(spec: &DiagramSpec) -> Vec<String> {
    let repeats = |node: &crate::spec::SpecNode| {
        let Some(description) = given(&node.description) else { return false };
        let technology = given(&node.technology).unwrap_or_default();
        let known: HashSet<String> = words(&node.name).into_iter().chain(words(technology)).collect();
        let said = words(description);
        squeezed(description) == squeezed(&node.name)
            || (!technology.is_empty() && squeezed(description) == squeezed(technology))
            || (!said.is_empty() && said.iter().all(|word| known.contains(word)))
    };
    let repeating = spec.nodes.iter().filter(|node| repeats(node));
    repeating
        .map(|node| format!("node {}: the description only repeats the name or the technology — say what the node does on this diagram, or drop it", node.id))
        .collect()
}

/// The step number a relation shows: of its own label, else of the label of its fan.
fn step_number(spec: &DiagramSpec, relation: &SpecRelation) -> Option<u32> {
    let fan_label = relation.fan.as_ref().and_then(|id| spec.fans.iter().find(|fan| &fan.id == id)).and_then(|fan| given(&fan.label));
    let number = |label: &str| crate::text::step_number(label).and_then(|number| number.trim_end_matches('.').parse().ok());
    given(&relation.label).and_then(number).or_else(|| fan_label.and_then(number))
}

/// 6. The main path numbered in part: some of its relations show a step number, the others none.
fn numbered_in_part(spec: &DiagramSpec) -> Vec<String> {
    if spec.is_sequence() {
        return Vec::new();
    }
    let main: Vec<usize> = (0..spec.relations.len()).filter(|&at| spec.relations[at].is_primary()).collect();
    let bare: Vec<String> = main.iter().filter(|&&at| step_number(spec, &spec.relations[at]).is_none()).map(|&at| spec.relation_id(at)).collect();
    if bare.is_empty() || bare.len() == main.len() {
        return Vec::new();
    }
    vec![format!(
        "{}: the main path is numbered in part — these main relations show no step number; number every step of the path in story order, or none",
        relations_named(&bare)
    )]
}

/// 6. One step number on relations that are not one fan: the reader cannot tell which comes first.
fn shared_numbers(spec: &DiagramSpec) -> Vec<String> {
    if spec.is_sequence() {
        return Vec::new();
    }
    let fan_of: HashMap<usize, &str> = fans_of(spec).into_iter().flat_map(|(fan, relations)| relations.into_iter().map(move |at| (at, fan.id.as_str()))).collect();
    let mut numbered: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (at, relation) in spec.relations.iter().enumerate() {
        if let Some(number) = step_number(spec, relation) {
            numbered.entry(number).or_default().push(at);
        }
    }
    let mut advice = Vec::new();
    for (number, relations) in numbered {
        // A relation outside a fan is a unit of its own.
        let units: BTreeSet<(Option<&str>, Option<usize>)> =
            relations.iter().map(|at| match fan_of.get(at) { Some(fan) => (Some(*fan), None), None => (None, Some(*at)) }).collect();
        if units.len() > 1 {
            let ids: Vec<String> = relations.iter().map(|&at| spec.relation_id(at)).collect();
            advice.push(format!(
                "{}: one step number {number} on relations that are not one fan — give each step its own number, or make them one fan",
                relations_named(&ids)
            ));
        }
    }
    advice
}

/// 7. A frame that groups nothing: around a single node, or around every node of the diagram. Only the outermost of
/// such frames around everything is named. A frame that is an item of a flow is one section of a row of them, and is
/// left alone even around one node.
fn needless_frames(spec: &DiagramSpec) -> Vec<String> {
    let parent_of = spec.parent_container_of();
    let sections: HashSet<&str> = spec.flows.iter().flat_map(|flow| flow.items.iter().map(String::as_str)).collect();
    let frame_ids: HashSet<&str> = node_frames(spec).map(|container| container.id.as_str()).collect();
    let depth = spec.containers.len();
    let node_ids: HashSet<&str> = spec.nodes.iter().map(|node| node.id.as_str()).collect();
    let mut advice = Vec::new();
    for container in node_frames(spec) {
        if let [single] = container.contains.as_slice() {
            if node_ids.contains(single.as_str()) && !sections.contains(container.id.as_str()) {
                advice.push(format!("container {}: it frames the single node {single} — a frame around one node groups nothing; drop it, or put more in it", container.id));
                continue;
            }
        }
        let outermost = parent_of.get(&container.id).is_none_or(|parent| !frame_ids.contains(parent.as_str()));
        if outermost && spec.nodes.len() > 1 && crate::spec::container_places(spec, &container.id, depth).len() == spec.nodes.len() {
            advice.push(format!("container {}: it frames every node of the diagram — a frame around everything groups nothing; drop it", container.id));
        }
    }
    advice
}

/// 8. One signal word on every relation of a fan: their trunk carries the word once per relation.
fn repeated_fan_signals(spec: &DiagramSpec) -> Vec<String> {
    let mut advice = Vec::new();
    for (fan, relations) in fans_of(spec) {
        let words = |at: usize| spec.relations[at].signal.as_ref().map(|signal| signal.words().to_vec());
        let Some(first) = words(relations[0]).filter(|first| first.iter().any(|word| !word.trim().is_empty())) else { continue };
        if relations.iter().all(|&at| words(at).as_ref() == Some(&first)) {
            advice.push(format!(
                "fan {}: every relation carries the signal \"{}\" — the trunk shows it once per relation; keep it on one relation of the fan, or drop it",
                fan.id,
                first.join("\", \"")
            ));
        }
    }
    advice
}

#[cfg(test)]
mod tests {
    use crate::spec::tests::spec_from_json;

    fn advice(spec: &str) -> Vec<String> {
        super::advice(&spec_from_json(spec))
    }

    const THREE: &str = r#"{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}"#;

    #[test]
    fn signals_without_the_animation_are_advised() {
        let relations = r#""relations":[{"id":"x","from":"a","to":"b","signal":"crate"},{"from":"a","to":"c","reply":""}]"#;
        let off = advice(&format!(r#"{{"nodes":[{THREE}],{relations}}}"#));
        assert_eq!(off.len(), 1, "{off:?}");
        assert!(off[0].starts_with("relations x, r1: signal and reply are shown only"), "{off:?}");
        assert!(advice(&format!(r#"{{"nodes":[{THREE}],{relations},"style":{{"animation":"on"}}}}"#)).is_empty());
    }

    #[test]
    fn a_fan_label_every_relation_hides_is_advised() {
        let spec = |second: &str| {
            format!(r#"{{"nodes":[{THREE}],"fans":[{{"id":"f","label":"shared"}}],"relations":[{{"id":"r1","from":"a","to":"b","fan":"f","technology":"HTTP"}},{{"id":"r2","from":"a","to":"c","fan":"f"{second}}}]}}"#)
        };
        let hidden = advice(&spec(r#","label":"x""#));
        assert_eq!(hidden, ["fan f: the shared label is not drawn — every relation has its own label or technology (r1: technology, r2: label); drop them from the relations or the shared label from the fan"]);
        assert!(advice(&spec("")).is_empty());
    }

    #[test]
    fn a_mark_that_changes_no_bar_is_advised() {
        let spec = |mark: &str| {
            format!(
                r#"{{"kind":"sequence","nodes":[{THREE}],"relations":[{{"id":"call","from":"a","to":"b"{mark}}},{{"from":"b","to":"a"}},{{"id":"note","from":"a","to":"c","activate":false}}]}}"#
            )
        };
        // A call opens a bar by itself: `activate: true` says what the engine reads anyway.
        let idle = advice(&spec(r#","activate":true"#));
        assert_eq!(idle, ["relation call: \"activate\": true changes no bar — the bars come out the same without it; drop the mark"]);
        // A message nobody answers would open a bar: `activate: false` on it changes the picture.
        assert!(advice(&spec("")).is_empty(), "{:?}", advice(&spec("")));
    }

    #[test]
    fn three_typed_levels_are_advised() {
        let spec = |inner: &str| {
            format!(
                r#"{{"nodes":[{THREE},{{"id":"d","name":"D"}}],"containers":[{{"id":"o","type":"backend","contains":["m"]}},{{"id":"m","type":"backend","contains":["i","c"]}},{{"id":"i"{inner},"contains":["a","b"]}}]}}"#
            )
        };
        assert_eq!(
            advice(&spec(r#","type":"backend""#)),
            ["container i: containers o, m, i lie one inside another and each has a type — their fills add up and fade; leave the type on 2 levels at most"]
        );
        assert!(advice(&spec("")).is_empty());
    }

    #[test]
    fn a_description_that_repeats_is_advised() {
        let spec = |description: &str| {
            format!(r#"{{"nodes":[{{"id":"db","name":"Freight ledger","technology":"PostgreSQL","description":"{description}"}},{{"id":"b","name":"B"}}]}}"#)
        };
        for repeating in ["freight  LEDGER", "PostgreSQL", "Ledger, PostgreSQL"] {
            assert_eq!(advice(&spec(repeating)).len(), 1, "{repeating}");
        }
        assert!(advice(&spec("keeps the bookings of the freight")).is_empty());
    }

    #[test]
    fn a_main_path_numbered_in_part_is_advised() {
        let spec = |third: &str| {
            format!(
                r#"{{"nodes":[{THREE},{{"id":"d","name":"D"}}],"relations":[{{"id":"one","from":"a","to":"b","role":"main","label":"1. books"}},{{"id":"two","from":"b","to":"c","role":"main","label":"2. checks"}},{{"id":"three","from":"c","to":"d","role":"main","label":"{third}"}}]}}"#
            )
        };
        assert_eq!(
            advice(&spec("stores")),
            ["relation three: the main path is numbered in part — these main relations show no step number; number every step of the path in story order, or none"]
        );
        assert!(advice(&spec("3. stores")).is_empty());
        assert_eq!(
            advice(&spec("2. stores")),
            ["relations two, three: one step number 2 on relations that are not one fan — give each step its own number, or make them one fan"]
        );
    }

    #[test]
    fn one_number_in_a_fan_is_silent() {
        let spec = format!(
            r#"{{"nodes":[{THREE}],"fans":[{{"id":"f","label":"1. relays"}}],"relations":[{{"from":"a","to":"b","fan":"f","role":"main"}},{{"from":"a","to":"c","fan":"f","role":"main"}}]}}"#
        );
        assert!(advice(&spec).is_empty(), "{:?}", advice(&spec));
    }

    #[test]
    fn needless_frames_are_advised() {
        let single = format!(r#"{{"nodes":[{THREE}],"containers":[{{"id":"lone","contains":["a"]}}]}}"#);
        assert_eq!(advice(&single), ["container lone: it frames the single node a — a frame around one node groups nothing; drop it, or put more in it"]);
        let all = format!(r#"{{"nodes":[{THREE}],"containers":[{{"id":"all","contains":["a","in"]}},{{"id":"in","contains":["b","c"]}}]}}"#);
        assert_eq!(advice(&all), ["container all: it frames every node of the diagram — a frame around everything groups nothing; drop it"]);
        let some = format!(r#"{{"nodes":[{THREE}],"containers":[{{"id":"two","contains":["a","b"]}}]}}"#);
        assert!(advice(&some).is_empty());
        let sections = format!(
            r#"{{"nodes":[{THREE}],"containers":[{{"id":"one","contains":["a"]}},{{"id":"two","contains":["b","c"]}}],"flows":[{{"id":"f","kind":"left-to-right","items":["one","two"]}}]}}"#
        );
        assert!(advice(&sections).is_empty(), "{:?}", advice(&sections));
    }

    #[test]
    fn one_signal_on_every_relation_of_a_fan_is_advised() {
        let spec = |second: &str| {
            format!(
                r#"{{"nodes":[{THREE}],"style":{{"animation":"on"}},"fans":[{{"id":"f"}}],"relations":[{{"from":"a","to":"b","fan":"f","signal":"crate"}},{{"from":"a","to":"c","fan":"f","signal":"{second}"}}]}}"#
            )
        };
        assert_eq!(
            advice(&spec("crate")),
            ["fan f: every relation carries the signal \"crate\" — the trunk shows it once per relation; keep it on one relation of the fan, or drop it"]
        );
        assert!(advice(&spec("bill")).is_empty());
    }
}
