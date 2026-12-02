//! The layout file: the placement of the picture, its score and the search's stats. Its routes are the placement laid
//! afresh, so geometry and SVG are rebuilt from it without a search. The picture carries its layout as one line of
//! JSON; a layout is also read from a JSON file, pretty or not. The picture model itself — `picture.rs`.

use crate::placement::evolution::SearchStats;
use crate::genes::Genes;
use crate::picture::{CDATA_END, CDATA_SPLIT, LAYOUT_CLOSE, LAYOUT_OPEN, LayoutIds, SPEC_CLOSE, SPEC_OPEN};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const LAYOUT_FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayoutFile {
    pub format_version: u32,
    pub engine_version: String,
    /// Hash of the spec the layout was built from, its styles left out.
    pub spec_hash: String,
    /// Hash of the structure the search worked on (`DiagramGraph::structure_hash`): while it is the spec's, `draw`
    /// draws from the layout without a search. None — a layout not written by a search.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure_hash: Option<String>,
    pub random_seed: u32,
    pub score: ScoreRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<SearchStats>,
    pub genes: Genes,
    /// Nodes, relations and split fans of the genes by name: they carry a previous layout onto a new spec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<LayoutIds>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoreRecord {
    pub total: f64,
    pub parts: serde_json::Map<String, serde_json::Value>,
}

pub fn write_json<T: Serialize>(file: &Path, value: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|error| format!("{}: {error}", file.display()))?;
    std::fs::write(file, format!("{text}\n"))
        .map_err(|error| format!("{}: {error}", file.display()))
}

/// A layout from a file: a picture gives the layout it carries, any other file is the layout as JSON.
pub fn read_layout(file: &Path) -> Result<LayoutFile, String> {
    read_layout_carried(file).map(|(layout, _)| layout)
}

/// A layout from a file, and for a picture also the text it carries, word for word: drawn again, the picture carries
/// the same text and so the same bytes.
pub fn read_layout_carried(file: &Path) -> Result<(LayoutFile, Option<String>), String> {
    let text = std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
    layout_of_text(&text).map_err(|error| format!("{}: {error}", file.display()))
}

/// The layout of the text of a file: of a picture, the layout it carries and that text; else the text as JSON.
fn layout_of_text(text: &str) -> Result<(LayoutFile, Option<String>), String> {
    let carried = match is_picture(text) {
        true => Some(layout_in(text).ok_or("the picture carries no layout")?),
        false => None,
    };
    let layout = serde_json::from_str(carried.as_deref().unwrap_or(text)).map_err(|error| error.to_string())?;
    Ok((layout, carried))
}

/// A picture by its content: markup, not JSON.
fn is_picture(text: &str) -> bool {
    text.trim_start().starts_with('<')
}

/// The text of the spec a picture carries, word for word as its file was: its metadata, else the root cell of the
/// draw.io diagram it carries — written with it, or saved by draw.io. None in a picture drawn without one, and in
/// one whose diagram draw.io saved compressed.
pub fn spec_in(svg: &str) -> Option<String> {
    carried(svg, SPEC_OPEN, SPEC_CLOSE).or_else(|| crate::drawing::drawio::carried(svg, crate::drawing::drawio::SPEC_MARK))
}

/// The layout a picture of the search carries, one line of JSON, read as the spec is; none in a sequence, a Gantt
/// chart and a picture drawn without one.
pub fn layout_in(svg: &str) -> Option<String> {
    carried(svg, LAYOUT_OPEN, LAYOUT_CLOSE).or_else(|| crate::drawing::drawio::carried(svg, crate::drawing::drawio::LAYOUT_MARK))
}

/// The text of a metadata element of the picture, its CDATA sections joined back.
fn carried(svg: &str, open: &str, close: &str) -> Option<String> {
    let start = svg.find(open)? + open.len();
    let length = svg[start..].find(close)?;
    Some(svg[start..start + length].replace(CDATA_SPLIT, CDATA_END))
}

/// The layout as the picture carries it: one line of JSON.
pub fn layout_line(layout: &LayoutFile) -> Result<String, String> {
    serde_json::to_string(layout).map_err(|error| format!("layout: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use crate::settings::Settings;
    use crate::spec::tests::spec_from_json;

    /// A layout whose ids hold the end of a CDATA section.
    const LAYOUT: &str = r#"{"format_version":1,"engine_version":"0.1.0","spec_hash":"hash","random_seed":1,
        "score":{"total":189.89666666666668,"parts":{"length":49.0}},
        "stats":{"evaluations":10,"generations":1,"milliseconds":2,"cpu_milliseconds":3,"threads":1},
        "genes":{"row":[0,1],"column":[0,0],"extra_column_rails":[],"extra_row_rails":[],"routing_order":"primary-first",
        "routing_seed":7,"avoided_sides":{},"split_fans":[]},
        "ids":{"nodes":["a]]>b","c"],"edges":["a]]>b>c#0"]}}"#;

    /// A picture drawn with a spec and a layout: every node and relation of the spec, both carried at its end.
    fn picture(layout_text: Option<String>) -> String {
        let settings = Settings::for_tests();
        let text = r#"{"kind":"sequence","nodes":[{"id":"a]]>b","name":"A"},{"id":"c","name":"C"}],"relations":[{"from":"a]]>b","to":"c"}]}"#;
        let spec = spec_from_json(text);
        let sizes = crate::kinds::sequence::sequence_sizes(&spec, &settings);
        let mut geometry = crate::kinds::sequence::build_sequence(&spec, "hash", &sizes, &settings).unwrap();
        geometry.spec_text = Some(text.to_string());
        geometry.layout_text = layout_text;
        crate::drawing::svg::render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence)
    }

    /// The picture gives back the line it carries word for word, the end of a CDATA section in it too, and the
    /// layout of that line; its spec stays its own.
    #[test]
    fn a_picture_gives_back_its_layout_word_for_word() {
        let layout: LayoutFile = serde_json::from_str(LAYOUT).unwrap();
        let line = layout_line(&layout).unwrap();
        assert!(!line.contains('\n') && line.contains("a]]>b"));
        let svg = picture(Some(line.clone()));
        assert!(svg.find(r#"<metadata id="genetic-spec">"#).unwrap() < svg.find(r#"<metadata id="genetic-layout">"#).unwrap());
        assert_eq!(layout_in(&svg).as_deref(), Some(line.as_str()));
        assert!(spec_in(&svg).unwrap().starts_with(r#"{"kind":"sequence""#));
        let (read, carried) = layout_of_text(&svg).unwrap();
        assert_eq!(carried.as_deref(), Some(line.as_str()));
        assert_eq!(layout_line(&read).unwrap(), line);
        assert_eq!(read.ids.unwrap().nodes[0], "a]]>b");
    }

    /// A layout an older engine wrote, with the routing choices of its genes and its routes: read with those ignored.
    /// The placement stays — the slots, the split fans, a pinned port —, and written again the layout carries none of
    /// the rest.
    #[test]
    fn an_old_layout_is_read_with_its_routing_ignored() {
        let old = r#"{"format_version":1,"engine_version":"0.1.0","spec_hash":"hash","random_seed":1,
            "score":{"total":10.0,"parts":{}},
            "genes":{"row":[0,1],"column":[0,0],"extra_column_rails":[0,2],"extra_row_rails":[1],"routing_order":"degree-first",
            "routing_seed":7,"avoided_sides":{"0":{"incoming":[1]}},"split_fans":[0],"split_at_source":[0],"fan_hub_sides":{"0":4},
            "avoided_ports":{"0":{"source":[3],"target_pin":[2,1]}},"routed_before":[[0,1]],"trunk_offsets":{"0":2}},
            "routing":{"width_rails":9,"height_rails":9,"column_starts":[2],"row_starts":[2,6],
            "routes":[{"edge":"a>b#1","source_side":1,"source_offset":2,"target_side":3,"target_offset":2,"points":[[2,4],[2,6]]}]},
            "ids":{"nodes":["a","b"],"edges":["a>b#1"],"split_fans":[["a>b#1"]],"hub_fans":{"0":["a>b#1"]}}}"#;
        let layout: LayoutFile = serde_json::from_str(old).unwrap();
        assert_eq!((layout.genes.row.as_slice(), layout.genes.column.as_slice()), ([0, 1].as_slice(), [0, 0].as_slice()));
        assert_eq!(layout.genes.split_fans, vec![0]);
        let pins = crate::genes::PortPins { source_pin: None, target_pin: Some((2, 1)) };
        assert_eq!(layout.genes.pins, BTreeMap::from([(0, pins)]));
        let written = layout_line(&layout).unwrap();
        for gone in ["extra_column_rails", "routing_order", "routing_seed", "avoided_sides", "split_at_source", "fan_hub_sides",
            "routed_before", "trunk_offsets", "routing", "hub_fans", "\"source\""] {
            assert!(!written.contains(gone), "{gone} in {written}");
        }
        assert!(written.contains(r#""avoided_ports":{"0":{"target_pin":[2,1]}}"#), "{written}");
    }

    /// A layout JSON is read as it is, pretty or one line; a picture without a layout says so.
    #[test]
    fn a_layout_comes_from_json_or_from_a_picture_that_carries_one() {
        let layout: LayoutFile = serde_json::from_str(LAYOUT).unwrap();
        let pretty = serde_json::to_string_pretty(&layout).unwrap();
        let (read, carried) = layout_of_text(&pretty).unwrap();
        assert_eq!((layout_line(&read).unwrap(), carried), (layout_line(&layout).unwrap(), None));
        let bare = picture(None);
        assert!(!bare.contains("genetic-layout"));
        assert_eq!(layout_of_text(&bare).err().as_deref(), Some("the picture carries no layout"));
    }

    /// The picture carries the spec word for word, the end of a CDATA section in it too, and gives it back.
    #[test]
    fn a_picture_gives_back_its_spec_word_for_word() {
        let text = "{\"title\": \"a]]>b\"}\n";
        let carried = format!("<svg>\n  {SPEC_OPEN}{}{SPEC_CLOSE}\n</svg>\n", text.replace(CDATA_END, CDATA_SPLIT));
        assert_eq!(spec_in(&carried).as_deref(), Some(text));
        assert_eq!(carried.matches(CDATA_END).count(), 2);
        assert_eq!(spec_in("<svg></svg>"), None);
    }
}
