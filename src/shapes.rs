//! Shapes of nodes and frames: an outline drawn inside the box a node or a frame has, with the room it takes from the
//! content — its padding —, the ports it opens and where its text stands. The catalogue `assets/shapes.toml`,
//! embedded in the binary, holds the engine's shapes in the form an author writes one of their own: an SVG fragment of
//! a few geometric elements whose numbers may be expressions of the box's width `w` and height `h` in braces —
//! `{w}`, `{h-8}` —, so its fixed details keep their size on every box.
//!
//! The routing never sees an outline: it routes on the boxes. The drawing draws the outline in the box, lays the
//! content in the box less the padding and draws the piece of every line at a port on until it meets the outline
//! (`first_hit`).

use serde::Deserialize;
use serde_json::Value;
use std::sync::{Arc, OnceLock};

use crate::text::number;

/// The catalogue of shapes.
const SHAPES_TOML: &str = include_str!("../assets/shapes.toml");

/// The default shape: today's rounded rectangle, drawn by the code of a node without a shape.
pub const BOX: &str = "box";

/// The elements an outline may hold, and their attributes: geometry alone, the colours come from the type.
const ELEMENTS: [&str; 7] = ["path", "rect", "circle", "ellipse", "polygon", "polyline", "line"];
const ATTRIBUTES: [&str; 16] = ["d", "x", "y", "width", "height", "rx", "ry", "cx", "cy", "r", "points", "x1", "y1", "x2", "y2", "class"];
/// The values of `class`: a part stroked only, and a part filled with the border colour.
const LINE_CLASS: &str = "line";
const MARK_CLASS: &str = "mark";

/// A sample box an outline is tried on when its type is read: about a node of one slot.
const SAMPLE_BOX: [f64; 2] = [216.0, 72.0];
/// How far a point of an outline may stand out of its box, pixels: the rounding of the numbers put in.
pub const OUT_OF_BOX_TOLERANCE: f64 = 0.5;
/// The fewest and the most straight pieces a curve is flattened into.
const MIN_PIECES: usize = 2;
const MAX_PIECES: usize = 64;
/// A ray's hit no nearer than this behind its start still counts: an end that lies on the outline already.
const HIT_BEHIND: f64 = 0.01;

/// How a part of an outline is painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    /// Filled with the type's fill and stroked with its border: what the lines are drawn on to.
    Body,
    /// Stroked only: the rim of a cap, the bar of a window.
    Line,
    /// Filled with the border colour: the dots of a window.
    Mark,
}

/// The ports a shape opens on each side of its node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ports {
    /// Every port the routing opens on a box.
    All,
    /// The middle of each side alone: a shape whose outline lies far inside its box away from the middles.
    Middle,
}

/// Where the texts of a node stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextPlace {
    /// Inside the outline, in the box less the padding.
    Inside,
    /// Beside a small figure: the name at its upper right.
    Beside,
    /// No text: the name shows under the pointer.
    None,
}

impl TextPlace {
    /// A node of this text place is a figure: its outline drawn small in the middle of its slot.
    pub fn is_figure(self) -> bool {
        self != TextPlace::Inside
    }

    fn of(value: &str) -> Option<TextPlace> {
        match value {
            "inside" => Some(TextPlace::Inside),
            "beside" => Some(TextPlace::Beside),
            "none" => Some(TextPlace::None),
            _ => None,
        }
    }
}

/// A resolved shape: the outline, the room it takes from the content, its ports and its text. `outline` None —
/// today's rounded rectangle.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    /// The catalogue name, or `outline` for an author's own.
    pub name: String,
    pub outline: Option<Arc<Outline>>,
    /// Top, right, bottom, left, pixels: added to the margins the content keeps in every node.
    pub padding: [f64; 4],
    pub ports: Ports,
    pub text: TextPlace,
    /// The style of the same shape among draw.io's; None — a rectangle there.
    pub drawio: Option<String>,
    /// How far down draw.io's shape starts its label, a share of the cell's height: draw.io's person starts it under
    /// its own head. 0 for the rest.
    pub drawio_label_drop: f64,
}

impl Shape {
    /// The shape draws as a node without one: today's box, no padding, the text inside.
    pub fn is_plain(&self) -> bool {
        self.outline.is_none() && self.padding == [0.0; 4] && self.text == TextPlace::Inside && self.ports == Ports::All
    }

    /// The shape opens the middle port of each side alone.
    pub fn middle_ports(&self) -> bool {
        self.ports == Ports::Middle
    }

    /// The name of the shape in the key of a legend item and in a made type: the catalogue name, or the outline's
    /// own text for an author's.
    pub fn key(&self) -> String {
        match &self.outline {
            Some(outline) if self.name == OWN => outline.source.clone(),
            _ => self.name.clone(),
        }
    }
}

/// The name of an author's own outline.
const OWN: &str = "outline";

// ---------------------------------------------------------------------------------------------------------------------
// Expressions

#[derive(Debug, Clone, PartialEq)]
enum Expr {
    Number(f64),
    Width,
    Height,
    Negative(Box<Expr>),
    Binary(char, Box<Expr>, Box<Expr>),
}

impl Expr {
    fn value(&self, w: f64, h: f64) -> f64 {
        match self {
            Expr::Number(value) => *value,
            Expr::Width => w,
            Expr::Height => h,
            Expr::Negative(inner) => -inner.value(w, h),
            Expr::Binary(op, a, b) => {
                let (a, b) = (a.value(w, h), b.value(w, h));
                match op {
                    '+' => a + b,
                    '-' => a - b,
                    '*' => a * b,
                    _ => a / b,
                }
            }
        }
    }
}

/// The grammar of an expression, for its errors.
const EXPRESSION_GRAMMAR: &str = "an expression takes numbers, w, h, + - * / and parentheses";

struct ExprParser<'a> {
    chars: Vec<char>,
    at: usize,
    source: &'a str,
}

impl ExprParser<'_> {
    fn parse(source: &str) -> Result<Expr, String> {
        let mut parser = ExprParser { chars: source.chars().collect(), at: 0, source };
        let expr = parser.sum()?;
        parser.blank();
        match parser.peek() {
            None => Ok(expr),
            Some(c) => Err(parser.error(&format!("unexpected \"{c}\""))),
        }
    }

    fn error(&self, what: &str) -> String {
        format!("\"{{{}}}\": {what}; {EXPRESSION_GRAMMAR}", self.source)
    }

    fn blank(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn sum(&mut self) -> Result<Expr, String> {
        let mut left = self.product()?;
        loop {
            self.blank();
            match self.peek() {
                Some(op @ ('+' | '-')) => {
                    self.at += 1;
                    left = Expr::Binary(op, Box::new(left), Box::new(self.product()?));
                }
                _ => return Ok(left),
            }
        }
    }

    fn product(&mut self) -> Result<Expr, String> {
        let mut left = self.factor()?;
        loop {
            self.blank();
            match self.peek() {
                Some(op @ ('*' | '/')) => {
                    self.at += 1;
                    left = Expr::Binary(op, Box::new(left), Box::new(self.factor()?));
                }
                _ => return Ok(left),
            }
        }
    }

    fn factor(&mut self) -> Result<Expr, String> {
        self.blank();
        match self.peek() {
            Some('-') => {
                self.at += 1;
                Ok(Expr::Negative(Box::new(self.factor()?)))
            }
            Some('(') => {
                self.at += 1;
                let inner = self.sum()?;
                self.blank();
                if self.peek() != Some(')') {
                    return Err(self.error("a \"(\" is not closed"));
                }
                self.at += 1;
                Ok(inner)
            }
            Some(c) if c.is_ascii_digit() || c == '.' => {
                let start = self.at;
                while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
                    self.at += 1;
                }
                let text: String = self.chars[start..self.at].iter().collect();
                text.parse().map(Expr::Number).map_err(|_| self.error(&format!("\"{text}\" is no number")))
            }
            Some(c) if c.is_alphabetic() => {
                let start = self.at;
                while self.peek().is_some_and(char::is_alphanumeric) {
                    self.at += 1;
                }
                let name: String = self.chars[start..self.at].iter().collect();
                match name.as_str() {
                    "w" => Ok(Expr::Width),
                    "h" => Ok(Expr::Height),
                    _ => Err(self.error(&format!("unknown name \"{name}\""))),
                }
            }
            Some(c) => Err(self.error(&format!("unexpected \"{c}\""))),
            None => Err(self.error("the expression ends too soon")),
        }
    }
}

/// An attribute's value: text with expressions in braces.
#[derive(Debug, Clone, PartialEq)]
enum Piece {
    Text(String),
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq)]
struct Template(Vec<Piece>);

impl Template {
    fn parse(source: &str) -> Result<Template, String> {
        let mut pieces = Vec::new();
        let mut rest = source;
        while let Some(open) = rest.find('{') {
            if open > 0 {
                pieces.push(Piece::Text(rest[..open].to_string()));
            }
            let Some(close) = rest[open..].find('}') else {
                return Err(format!("\"{rest}\": a \"{{\" is not closed"));
            };
            pieces.push(Piece::Expr(ExprParser::parse(&rest[open + 1..open + close])?));
            rest = &rest[open + close + 1..];
        }
        if rest.contains('}') {
            return Err(format!("\"{source}\": a \"}}\" without its \"{{\""));
        }
        if !rest.is_empty() {
            pieces.push(Piece::Text(rest.to_string()));
        }
        Ok(Template(pieces))
    }

    /// The text with the box's numbers put in.
    fn put(&self, w: f64, h: f64) -> String {
        self.0
            .iter()
            .map(|piece| match piece {
                Piece::Text(text) => text.clone(),
                Piece::Expr(expr) => number(expr.value(w, h)),
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Fragments

#[derive(Debug, Clone, PartialEq)]
struct Part {
    element: String,
    attributes: Vec<(String, Template)>,
    paint: Paint,
}

/// An outline: the parts of an SVG fragment, read and checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    parts: Vec<Part>,
    /// The fragment as written: the key of an author's own outline.
    source: String,
}

/// A straight or curved step of a path, in absolute coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Move([f64; 2]),
    Line([f64; 2]),
    Cubic([f64; 2], [f64; 2], [f64; 2]),
    Quad([f64; 2], [f64; 2]),
    Arc { radii: [f64; 2], rotation: f64, large: bool, sweep: bool, to: [f64; 2] },
    Close,
}

impl Outline {
    /// Reads an outline: an SVG fragment of the elements and attributes of the allow list, at least one part of the
    /// body. The error says what is wrong, for the caller to name the type or the element.
    pub fn read(source: &str) -> Result<Outline, String> {
        let mut parts = Vec::new();
        let mut rest = source.trim_start();
        while !rest.is_empty() {
            let Some(after) = rest.strip_prefix('<') else {
                return Err(format!("text is not allowed in an outline: \"{}\"", first_words(rest)));
            };
            let name_end = after.find(|c: char| c.is_whitespace() || c == '/' || c == '>').unwrap_or(after.len());
            let element = &after[..name_end];
            if !ELEMENTS.contains(&element) {
                let shown = element.trim_start_matches(['!', '?']);
                return Err(format!("<{shown}> is not allowed in an outline; elements: {}", ELEMENTS.join(", ")));
            }
            let mut body = &after[name_end..];
            let mut attributes = Vec::new();
            let mut paint = Paint::Body;
            loop {
                body = body.trim_start();
                if let Some(next) = body.strip_prefix("/>") {
                    rest = next;
                    break;
                }
                if let Some(next) = body.strip_prefix('>') {
                    let close = format!("</{element}>");
                    let Some(next) = next.trim_start().strip_prefix(close.as_str()) else {
                        return Err(format!("<{element}> holds something or is not closed; write it as <{element} … />"));
                    };
                    rest = next;
                    break;
                }
                let Some(equals) = body.find('=') else {
                    return Err(format!("<{element}> is not closed"));
                };
                let name = body[..equals].trim();
                if !ATTRIBUTES.contains(&name) {
                    return Err(format!("attribute \"{name}\" is not allowed in an outline; attributes: {}", ATTRIBUTES.join(", ")));
                }
                let value_start = body[equals + 1..].trim_start();
                let quote = value_start.chars().next().filter(|c| *c == '"' || *c == '\'');
                let Some(quote) = quote else {
                    return Err(format!("attribute \"{name}\" takes a quoted value"));
                };
                let Some(end) = value_start[1..].find(quote) else {
                    return Err(format!("attribute \"{name}\": its quote is not closed"));
                };
                let value = &value_start[1..1 + end];
                body = &value_start[end + 2..];
                if name == "class" {
                    paint = match value {
                        LINE_CLASS => Paint::Line,
                        MARK_CLASS => Paint::Mark,
                        _ => return Err(format!("class \"{value}\" is not allowed in an outline; classes: {LINE_CLASS}, {MARK_CLASS}")),
                    };
                } else {
                    attributes.push((name.to_string(), Template::parse(value)?));
                }
            }
            parts.push(Part { element: element.to_string(), attributes, paint });
            rest = rest.trim_start();
        }
        if !parts.iter().any(|part| part.paint == Paint::Body) {
            return Err("the outline has no body part".to_string());
        }
        let outline = Outline { parts, source: source.trim().to_string() };
        outline.steps(SAMPLE_BOX[0], SAMPLE_BOX[1])?;
        Ok(outline)
    }

    /// The steps of every part in a box of `w` by `h` at the origin.
    fn steps(&self, w: f64, h: f64) -> Result<Vec<(Paint, Vec<Step>)>, String> {
        self.parts.iter().map(|part| Ok((part.paint, part_steps(part, w, h)?))).collect()
    }

    /// The outline drawn in the box at `x`, `y` of `w` by `h`: each part as the `d` of a path, with its paint.
    pub fn drawn(&self, [x, y, w, h]: [f64; 4]) -> Vec<(Paint, String)> {
        self.steps(w, h)
            .expect("an outline is checked when it is read")
            .into_iter()
            .map(|(paint, steps)| (paint, path_data(&steps, [x, y])))
            .collect()
    }

    /// The parts of the body in the box, flattened into polylines: closed where the part closes or fills.
    pub fn body(&self, [x, y, w, h]: [f64; 4], flatness: f64) -> Vec<Vec<[f64; 2]>> {
        self.steps(w, h)
            .expect("an outline is checked when it is read")
            .into_iter()
            .filter(|(paint, _)| *paint == Paint::Body)
            .flat_map(|(_, steps)| flattened(&steps, flatness))
            .map(|points| points.into_iter().map(|[px, py]| [px + x, py + y]).collect())
            .collect()
    }

    /// How far the body stands out of its box of `w` by `h`, pixels; 0 — inside.
    pub fn out_of_box(&self, w: f64, h: f64, flatness: f64) -> f64 {
        self.body([0.0, 0.0, w, h], flatness)
            .iter()
            .flatten()
            .map(|&[px, py]| (-px).max(px - w).max(-py).max(py - h))
            .fold(0.0, f64::max)
    }
}

/// The start of a text, for an error.
fn first_words(text: &str) -> String {
    text.chars().take(20).collect()
}

/// The numbers of an attribute of a part, the box's put in.
fn attribute_numbers(part: &Part, name: &str, w: f64, h: f64) -> Result<Option<Vec<f64>>, String> {
    let Some((_, template)) = part.attributes.iter().find(|(attribute, _)| attribute == name) else {
        return Ok(None);
    };
    let text = template.put(w, h);
    let mut lexer = Lexer::new(&text);
    let mut numbers = Vec::new();
    while lexer.more() {
        numbers.push(lexer.number().ok_or_else(|| format!("<{}> {name}=\"{text}\": not a list of numbers", part.element))?);
    }
    Ok(Some(numbers))
}

fn one_number(part: &Part, name: &str, w: f64, h: f64) -> Result<f64, String> {
    match attribute_numbers(part, name, w, h)?.as_deref() {
        None => Ok(0.0),
        Some([value]) => Ok(*value),
        Some(_) => Err(format!("<{}> {name}: one number", part.element)),
    }
}

fn part_steps(part: &Part, w: f64, h: f64) -> Result<Vec<Step>, String> {
    let n = |name: &str| one_number(part, name, w, h);
    Ok(match part.element.as_str() {
        "path" => {
            let Some((_, template)) = part.attributes.iter().find(|(name, _)| name == "d") else {
                return Err("<path> without d".to_string());
            };
            path_steps(&template.put(w, h))?
        }
        "rect" => {
            let [x, y, width, height] = [n("x")?, n("y")?, n("width")?, n("height")?];
            let has = |name: &str| part.attributes.iter().any(|(attribute, _)| attribute == name);
            let (mut rx, mut ry) = (n("rx")?, n("ry")?);
            if has("rx") && !has("ry") {
                ry = rx;
            }
            if has("ry") && !has("rx") {
                rx = ry;
            }
            rounded_rect([x, y, width, height], [rx.min(width / 2.0), ry.min(height / 2.0)])
        }
        "circle" => {
            let r = n("r")?;
            ellipse([n("cx")?, n("cy")?], [r, r])
        }
        "ellipse" => ellipse([n("cx")?, n("cy")?], [n("rx")?, n("ry")?]),
        "line" => vec![Step::Move([n("x1")?, n("y1")?]), Step::Line([n("x2")?, n("y2")?])],
        element => {
            let numbers = attribute_numbers(part, "points", w, h)?.unwrap_or_default();
            if numbers.len() < 4 || numbers.len() % 2 == 1 {
                return Err(format!("<{element}> points: pairs of numbers, two at least"));
            }
            let mut steps: Vec<Step> = numbers
                .chunks(2)
                .enumerate()
                .map(|(index, pair)| if index == 0 { Step::Move([pair[0], pair[1]]) } else { Step::Line([pair[0], pair[1]]) })
                .collect();
            if element == "polygon" {
                steps.push(Step::Close);
            }
            steps
        }
    })
}

fn rounded_rect([x, y, width, height]: [f64; 4], [rx, ry]: [f64; 2]) -> Vec<Step> {
    let (right, bottom) = (x + width, y + height);
    if rx <= 0.0 || ry <= 0.0 {
        return vec![Step::Move([x, y]), Step::Line([right, y]), Step::Line([right, bottom]), Step::Line([x, bottom]), Step::Close];
    }
    let arc = |to: [f64; 2]| Step::Arc { radii: [rx, ry], rotation: 0.0, large: false, sweep: true, to };
    vec![
        Step::Move([x + rx, y]),
        Step::Line([right - rx, y]),
        arc([right, y + ry]),
        Step::Line([right, bottom - ry]),
        arc([right - rx, bottom]),
        Step::Line([x + rx, bottom]),
        arc([x, bottom - ry]),
        Step::Line([x, y + ry]),
        arc([x + rx, y]),
        Step::Close,
    ]
}

fn ellipse([cx, cy]: [f64; 2], [rx, ry]: [f64; 2]) -> Vec<Step> {
    let arc = |to: [f64; 2]| Step::Arc { radii: [rx, ry], rotation: 0.0, large: false, sweep: true, to };
    vec![Step::Move([cx - rx, cy]), arc([cx + rx, cy]), arc([cx - rx, cy]), Step::Close]
}

/// A reader of the numbers and letters of a path's data.
struct Lexer<'a> {
    text: &'a [u8],
    at: usize,
}

impl<'a> Lexer<'a> {
    fn new(text: &'a str) -> Lexer<'a> {
        Lexer { text: text.as_bytes(), at: 0 }
    }

    fn skip(&mut self) {
        while self.at < self.text.len() && (self.text[self.at].is_ascii_whitespace() || self.text[self.at] == b',') {
            self.at += 1;
        }
    }

    fn more(&mut self) -> bool {
        self.skip();
        self.at < self.text.len()
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip();
        self.text.get(self.at).copied()
    }

    fn starts_number(&mut self) -> bool {
        self.peek().is_some_and(|c| c.is_ascii_digit() || c == b'-' || c == b'+' || c == b'.')
    }

    fn number(&mut self) -> Option<f64> {
        self.skip();
        let start = self.at;
        if matches!(self.text.get(self.at), Some(b'-' | b'+')) {
            self.at += 1;
        }
        let mut dot = false;
        while let Some(&c) = self.text.get(self.at) {
            if c.is_ascii_digit() || (c == b'.' && !dot) {
                dot |= c == b'.';
                self.at += 1;
            } else {
                break;
            }
        }
        if matches!(self.text.get(self.at), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.text.get(self.at), Some(b'-' | b'+')) {
                self.at += 1;
            }
            while self.text.get(self.at).is_some_and(u8::is_ascii_digit) {
                self.at += 1;
            }
        }
        std::str::from_utf8(&self.text[start..self.at]).ok()?.parse().ok()
    }

    fn flag(&mut self) -> Option<bool> {
        match self.peek()? {
            b'0' => {
                self.at += 1;
                Some(false)
            }
            b'1' => {
                self.at += 1;
                Some(true)
            }
            _ => None,
        }
    }
}

/// The steps of a path's data in absolute coordinates: `M L H V C S Q T A Z`, absolute and relative.
fn path_steps(data: &str) -> Result<Vec<Step>, String> {
    let error = || format!("d=\"{data}\": not a path the outline can read; commands M L H V C S Q T A Z");
    let mut lexer = Lexer::new(data);
    let mut steps = Vec::new();
    let (mut current, mut start) = ([0.0, 0.0], [0.0, 0.0]);
    let mut last_control: Option<(char, [f64; 2])> = None;
    let mut command = None;
    while lexer.more() {
        if let Some(c) = lexer.peek().filter(u8::is_ascii_alphabetic) {
            lexer.at += 1;
            command = Some(c as char);
        } else if command.is_none() {
            return Err(error());
        }
        let letter = command.ok_or_else(error)?;
        let relative = letter.is_ascii_lowercase();
        let upper = letter.to_ascii_uppercase();
        let point = |lexer: &mut Lexer, from: [f64; 2]| -> Result<[f64; 2], String> {
            let (x, y) = (lexer.number().ok_or_else(error)?, lexer.number().ok_or_else(error)?);
            Ok(if relative { [from[0] + x, from[1] + y] } else { [x, y] })
        };
        let mut control = None;
        match upper {
            'M' => {
                current = point(&mut lexer, current)?;
                start = current;
                steps.push(Step::Move(current));
                // Pairs after a move are lines.
                command = Some(if relative { 'l' } else { 'L' });
            }
            'L' => {
                current = point(&mut lexer, current)?;
                steps.push(Step::Line(current));
            }
            'H' => {
                let x = lexer.number().ok_or_else(error)?;
                current = [if relative { current[0] + x } else { x }, current[1]];
                steps.push(Step::Line(current));
            }
            'V' => {
                let y = lexer.number().ok_or_else(error)?;
                current = [current[0], if relative { current[1] + y } else { y }];
                steps.push(Step::Line(current));
            }
            'C' | 'S' => {
                let first = match upper {
                    'C' => point(&mut lexer, current)?,
                    _ => match last_control {
                        Some(('C', c)) => [2.0 * current[0] - c[0], 2.0 * current[1] - c[1]],
                        _ => current,
                    },
                };
                let second = point(&mut lexer, current)?;
                let to = point(&mut lexer, current)?;
                steps.push(Step::Cubic(first, second, to));
                control = Some(('C', second));
                current = to;
            }
            'Q' | 'T' => {
                let c = match upper {
                    'Q' => point(&mut lexer, current)?,
                    _ => match last_control {
                        Some(('Q', c)) => [2.0 * current[0] - c[0], 2.0 * current[1] - c[1]],
                        _ => current,
                    },
                };
                let to = point(&mut lexer, current)?;
                steps.push(Step::Quad(c, to));
                control = Some(('Q', c));
                current = to;
            }
            'A' => {
                let radii = [lexer.number().ok_or_else(error)?.abs(), lexer.number().ok_or_else(error)?.abs()];
                let rotation = lexer.number().ok_or_else(error)?;
                let (large, sweep) = (lexer.flag().ok_or_else(error)?, lexer.flag().ok_or_else(error)?);
                let to = point(&mut lexer, current)?;
                steps.push(Step::Arc { radii, rotation, large, sweep, to });
                current = to;
            }
            'Z' => {
                steps.push(Step::Close);
                current = start;
                if lexer.starts_number() {
                    return Err(error());
                }
            }
            _ => return Err(error()),
        }
        last_control = control;
    }
    match steps.first() {
        Some(Step::Move(_)) => Ok(steps),
        _ => Err(error()),
    }
}

/// The data of a path of the steps, moved by `[x, y]`, in the engine's numbers.
fn path_data(steps: &[Step], [x, y]: [f64; 2]) -> String {
    let p = |[px, py]: [f64; 2]| format!("{} {}", number(px + x), number(py + y));
    let mut parts: Vec<String> = Vec::with_capacity(steps.len());
    for step in steps {
        parts.push(match *step {
            Step::Move(to) => format!("M{}", p(to)),
            Step::Line(to) => format!("L{}", p(to)),
            Step::Cubic(a, b, to) => format!("C{} {} {}", p(a), p(b), p(to)),
            Step::Quad(c, to) => format!("Q{} {}", p(c), p(to)),
            Step::Arc { radii, rotation, large, sweep, to } => format!(
                "A{} {} {} {} {} {}",
                number(radii[0]),
                number(radii[1]),
                number(rotation),
                u8::from(large),
                u8::from(sweep),
                p(to)
            ),
            Step::Close => "Z".to_string(),
        });
    }
    parts.join("")
}

fn pieces_for(length: f64, flatness: f64) -> usize {
    ((length / flatness.max(f64::EPSILON)).sqrt().ceil() as usize).clamp(MIN_PIECES, MAX_PIECES)
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The steps flattened into polylines, one per subpath; a closed subpath ends at its start again.
fn flattened(steps: &[Step], flatness: f64) -> Vec<Vec<[f64; 2]>> {
    let mut lines: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut current = [0.0, 0.0];
    for step in steps {
        match *step {
            Step::Move(to) => {
                lines.push(vec![to]);
                current = to;
            }
            Step::Line(to) => {
                lines.last_mut().expect("a path starts with a move").push(to);
                current = to;
            }
            Step::Cubic(a, b, to) => {
                let n = pieces_for(distance(current, a) + distance(a, b) + distance(b, to), flatness);
                let from = current;
                let line = lines.last_mut().expect("a path starts with a move");
                for index in 1..=n {
                    let t = index as f64 / n as f64;
                    let u = 1.0 - t;
                    let at = |k: usize| u * u * u * from[k] + 3.0 * u * u * t * a[k] + 3.0 * u * t * t * b[k] + t * t * t * to[k];
                    line.push([at(0), at(1)]);
                }
                current = to;
            }
            Step::Quad(c, to) => {
                let n = pieces_for(distance(current, c) + distance(c, to), flatness);
                let from = current;
                let line = lines.last_mut().expect("a path starts with a move");
                for index in 1..=n {
                    let t = index as f64 / n as f64;
                    let u = 1.0 - t;
                    let at = |k: usize| u * u * from[k] + 2.0 * u * t * c[k] + t * t * to[k];
                    line.push([at(0), at(1)]);
                }
                current = to;
            }
            Step::Arc { radii, rotation, large, sweep, to } => {
                let line = lines.last_mut().expect("a path starts with a move");
                line.extend(arc_points(current, radii, rotation, large, sweep, to, flatness));
                current = to;
            }
            Step::Close => {
                if let Some(line) = lines.last_mut() {
                    let first = line[0];
                    line.push(first);
                    current = first;
                }
            }
        }
    }
    lines
}

/// The points of an elliptical arc after its start, by its centre form (SVG 1.1, F.6.5): radii too small for the
/// chord are scaled up, as a viewer does.
fn arc_points(from: [f64; 2], [rx, ry]: [f64; 2], rotation: f64, large: bool, sweep: bool, to: [f64; 2], flatness: f64) -> Vec<[f64; 2]> {
    if rx <= 0.0 || ry <= 0.0 || distance(from, to) <= 0.0 {
        return vec![to];
    }
    let (sin, cos) = rotation.to_radians().sin_cos();
    let (dx, dy) = ((from[0] - to[0]) / 2.0, (from[1] - to[1]) / 2.0);
    let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let scale = (x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry)).max(1.0).sqrt();
    let (rx, ry) = (rx * scale, ry * scale);
    let numerator = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let denominator = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let sign = if large != sweep { 1.0 } else { -1.0 };
    let coefficient = sign * (numerator / denominator).max(0.0).sqrt();
    let (cx1, cy1) = (coefficient * rx * y1 / ry, -coefficient * ry * x1 / rx);
    let (cx, cy) = (cos * cx1 - sin * cy1 + (from[0] + to[0]) / 2.0, sin * cx1 + cos * cy1 + (from[1] + to[1]) / 2.0);
    let angle = |ux: f64, uy: f64| uy.atan2(ux);
    let start = angle((x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut delta = angle((-x1 - cx1) / rx, (-y1 - cy1) / ry) - start;
    let full = std::f64::consts::TAU;
    if sweep && delta < 0.0 {
        delta += full;
    } else if !sweep && delta > 0.0 {
        delta -= full;
    }
    let radius = rx.max(ry);
    let n = ((delta.abs() / (8.0 * flatness / radius).sqrt().max(f64::EPSILON)).ceil() as usize).clamp(MIN_PIECES, MAX_PIECES);
    let mut points: Vec<[f64; 2]> = (1..n)
        .map(|index| {
            let theta = start + delta * index as f64 / n as f64;
            let (s, c) = theta.sin_cos();
            [cx + rx * c * cos - ry * s * sin, cy + rx * c * sin + ry * s * cos]
        })
        .collect();
    points.push(to);
    points
}

/// The nearest point where a ray from `from` along `direction` meets the polylines, a hit just behind its start
/// included: the first point of an outline a line coming from outside meets. None — the ray misses them.
pub fn first_hit(lines: &[Vec<[f64; 2]>], from: [f64; 2], direction: [f64; 2]) -> Option<[f64; 2]> {
    let length = direction[0].hypot(direction[1]);
    if length <= 0.0 {
        return None;
    }
    let (dx, dy) = (direction[0] / length, direction[1] / length);
    let mut nearest: Option<f64> = None;
    for line in lines {
        for pair in line.windows(2) {
            let ([ax, ay], [bx, by]) = (pair[0], pair[1]);
            let (ex, ey) = (bx - ax, by - ay);
            let denominator = dx * ey - dy * ex;
            if denominator.abs() < f64::EPSILON {
                continue;
            }
            let (fx, fy) = (ax - from[0], ay - from[1]);
            let t = (fx * ey - fy * ex) / denominator;
            let s = (fx * dy - fy * dx) / denominator;
            if t >= -HIT_BEHIND && (0.0..=1.0).contains(&s) && nearest.is_none_or(|best| t < best) {
                nearest = Some(t);
            }
        }
    }
    nearest.map(|t| [from[0] + dx * t, from[1] + dy * t])
}

/// The distance from a point to the nearest piece of the polylines.
pub fn distance_to(lines: &[Vec<[f64; 2]>], point: [f64; 2]) -> f64 {
    lines
        .iter()
        .flat_map(|line| line.windows(2))
        .map(|pair| {
            let ([ax, ay], [bx, by]) = (pair[0], pair[1]);
            let (ex, ey) = (bx - ax, by - ay);
            let squared = ex * ex + ey * ey;
            let t = if squared > 0.0 { (((point[0] - ax) * ex + (point[1] - ay) * ey) / squared).clamp(0.0, 1.0) } else { 0.0 };
            distance(point, [ax + ex * t, ay + ey * t])
        })
        .fold(f64::INFINITY, f64::min)
}

// ---------------------------------------------------------------------------------------------------------------------
// The catalogue and the fields

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum PaddingValue {
    One(f64),
    Four([f64; 4]),
}

impl PaddingValue {
    fn sides(&self) -> [f64; 4] {
        match *self {
            PaddingValue::One(value) => [value; 4],
            PaddingValue::Four(sides) => sides,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogueShape {
    name: String,
    outline: String,
    padding: PaddingValue,
    ports: Ports,
    text: TextPlace,
    #[serde(default)]
    drawio: Option<String>,
    #[serde(default)]
    drawio_label_drop: f64,
}

#[derive(Deserialize)]
struct Catalogue {
    shape: Vec<CatalogueShape>,
}

fn catalogue() -> &'static [Shape] {
    static SHAPES: OnceLock<Vec<Shape>> = OnceLock::new();
    SHAPES.get_or_init(|| {
        toml::from_str::<Catalogue>(SHAPES_TOML)
            .expect("assets/shapes.toml: the built-in shape catalogue")
            .shape
            .into_iter()
            .map(|entry| Shape {
                outline: match entry.outline.trim().is_empty() {
                    true => None,
                    false => Some(Arc::new(
                        Outline::read(&entry.outline).unwrap_or_else(|error| panic!("assets/shapes.toml: shape \"{}\": {error}", entry.name)),
                    )),
                },
                name: entry.name,
                padding: entry.padding.sides(),
                ports: entry.ports,
                text: entry.text,
                drawio: entry.drawio,
                drawio_label_drop: entry.drawio_label_drop,
            })
            .collect()
    })
}

/// The names of the catalogue, in its order.
pub fn shape_names() -> Vec<&'static str> {
    catalogue().iter().map(|shape| shape.name.as_str()).collect()
}

/// A shape of the catalogue by name.
pub fn shape(name: &str) -> Option<&'static Shape> {
    catalogue().iter().find(|shape| shape.name == name)
}

/// The padding of a field's value: one number or four, each 0 or more.
fn padding_of(value: &Value) -> Result<[f64; 4], String> {
    let error = || "padding takes one number or four, each 0 or more".to_string();
    let sides = match value {
        Value::Number(number) => [number.as_f64().ok_or_else(error)?; 4],
        Value::Array(items) if items.len() == 4 => {
            let mut sides = [0.0; 4];
            for (side, item) in sides.iter_mut().zip(items) {
                *side = item.as_f64().ok_or_else(error)?;
            }
            sides
        }
        _ => return Err(error()),
    };
    match sides.iter().all(|side| side.is_finite() && *side >= 0.0) {
        true => Ok(sides),
        false => Err(error()),
    }
}

fn text_of(value: &Value) -> Result<TextPlace, String> {
    let error = || format!("text {value}: one of inside, beside, none");
    value.as_str().and_then(TextPlace::of).ok_or_else(error)
}

/// The shape of an element or a type from its fields `shape`, `padding` and `text`; None — none of them set. The
/// error says what is wrong, for the caller to name the type or the element.
pub fn resolve(shape_field: Option<&Value>, padding: Option<&Value>, text: Option<&Value>) -> Result<Option<Shape>, String> {
    if shape_field.is_none() && padding.is_none() && text.is_none() {
        return Ok(None);
    }
    let mut resolved = match shape_field {
        None => shape(BOX).expect("the catalogue holds the box").clone(),
        Some(Value::String(name)) => match shape(name) {
            Some(shape) => shape.clone(),
            None => return Err(format!("unknown shape \"{name}\"; shapes: {}", shape_names().join(", "))),
        },
        Some(Value::Object(fields)) => {
            if let Some(unknown) = fields.keys().find(|key| !["outline", "padding", "ports", "text"].contains(&key.as_str())) {
                return Err(format!("shape: unknown field \"{unknown}\"; fields: outline, padding, ports, text"));
            }
            let Some(source) = fields.get("outline").and_then(Value::as_str) else {
                return Err("shape: an outline of one's own takes `outline`, an SVG fragment".to_string());
            };
            let outline = Outline::read(source).map_err(|error| format!("shape: {error}"))?;
            let ports = match fields.get("ports").map(|value| value.as_str()) {
                None => Ports::All,
                Some(Some("all")) => Ports::All,
                Some(Some("middle")) => Ports::Middle,
                Some(_) => return Err("shape: ports takes all or middle".to_string()),
            };
            Shape {
                name: OWN.to_string(),
                outline: Some(Arc::new(outline)),
                padding: fields.get("padding").map(padding_of).transpose()?.unwrap_or([0.0; 4]),
                ports,
                text: fields.get("text").map(text_of).transpose()?.unwrap_or(TextPlace::Inside),
                drawio: None,
                drawio_label_drop: 0.0,
            }
        }
        Some(other) => return Err(format!("shape {other}: a name of the catalogue or a table with an outline")),
    };
    if let Some(padding) = padding {
        resolved.padding = padding_of(padding)?;
    }
    if let Some(text) = text {
        resolved.text = text_of(text)?;
    }
    Ok(Some(resolved))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FLAT: f64 = 0.25;

    #[test]
    fn expressions() {
        let value = |source: &str| ExprParser::parse(source).map(|expr| expr.value(200.0, 80.0));
        assert_eq!(value("w"), Ok(200.0));
        assert_eq!(value("h-12"), Ok(68.0));
        assert_eq!(value("w/2 - (h + 4) * 2"), Ok(-68.0));
        assert_eq!(value("-w"), Ok(-200.0));
        assert!(value("w+q").unwrap_err().contains("unknown name \"q\""));
        assert!(value("(w").unwrap_err().contains("not closed"));
        assert!(value("w+").unwrap_err().contains("ends too soon"));
        assert!(Template::parse("M0 {w").is_err());
        assert_eq!(Template::parse("M{w/2} 0").unwrap().put(100.0, 10.0), "M50 0");
    }

    #[test]
    fn the_allow_list() {
        for (source, said) in [
            ("<script>alert(1)</script>", "<script> is not allowed"),
            ("<foreignObject/>", "<foreignObject> is not allowed"),
            ("<svg/>", "<svg> is not allowed"),
            ("<path d=\"M0 0 H10\" href=\"x.svg\"/>", "attribute \"href\" is not allowed"),
            ("<path d=\"M0 0 H10\" onclick=\"x\"/>", "attribute \"onclick\" is not allowed"),
            ("<path d=\"M0 0 H10\" style=\"fill:red\"/>", "attribute \"style\" is not allowed"),
            ("<path d=\"M0 0 H10\" class=\"x\"/>", "class \"x\" is not allowed"),
            ("<path class=\"line\" d=\"M0 0 H10\"/>", "no body part"),
            ("<!-- a comment --><path d=\"M0 0 H10\"/>", "is not allowed in an outline"),
            ("text", "text is not allowed"),
            ("<path d=\"Q\"/>", "not a path"),
        ] {
            let error = Outline::read(source).unwrap_err();
            assert!(error.contains(said), "{source}: {error}");
        }
        assert!(Outline::read("<path d=\"M0 0 H{w} V{h} Z\"></path><circle class=\"mark\" cx=\"4\" cy=\"4\" r=\"2\"/>").is_ok());
    }

    #[test]
    fn drawn_in_the_box() {
        let outline = Outline::read("<path d=\"M0 0 H{w} v{h} h-{w} Z\"/><rect class=\"line\" x=\"2\" y=\"2\" width=\"4\" height=\"4\"/>").unwrap();
        let drawn = outline.drawn([10.0, 20.0, 100.0, 50.0]);
        assert_eq!(drawn[0], (Paint::Body, "M10 20L110 20L110 70L10 70Z".to_string()));
        assert_eq!(drawn[1], (Paint::Line, "M12 22L16 22L16 26L12 26Z".to_string()));
        // The same box writes the same bytes.
        assert_eq!(drawn, outline.drawn([10.0, 20.0, 100.0, 50.0]));
    }

    #[test]
    fn hits_from_outside() {
        let diamond = Outline::read("<path d=\"M{w/2} 0 L{w} {h/2} L{w/2} {h} L0 {h/2} Z\"/>").unwrap();
        let body = diamond.body([0.0, 0.0, 40.0, 40.0], FLAT);
        let hit = first_hit(&body, [-10.0, 20.0], [1.0, 0.0]).unwrap();
        assert!(distance(hit, [0.0, 20.0]) < 1e-9);
        let off = first_hit(&body, [10.0, -5.0], [0.0, 1.0]).unwrap();
        assert!(distance(off, [10.0, 10.0]) < 1e-9);
        // A concave outline: the first point met from outside stops the line.
        let notch = Outline::read("<path d=\"M0 0 H40 V40 H0 V30 H20 V10 H0 Z\"/>").unwrap();
        let hit = first_hit(&notch.body([0.0, 0.0, 40.0, 40.0], FLAT), [-5.0, 20.0], [1.0, 0.0]).unwrap();
        assert!(distance(hit, [20.0, 20.0]) < 1e-9);
        assert!(first_hit(&body, [-10.0, -10.0], [-1.0, 0.0]).is_none());
        let circle = Outline::read("<circle cx=\"{w/2}\" cy=\"{h/2}\" r=\"{w/2}\"/>").unwrap();
        let body = circle.body([0.0, 0.0, 40.0, 40.0], FLAT);
        let top = first_hit(&body, [20.0, -3.0], [0.0, 1.0]).unwrap();
        assert!(top[1].abs() < 1e-6, "{top:?}");
        assert!(distance_to(&body, [20.0, 40.0]) < FLAT);
    }

    #[test]
    fn fields() {
        let cylinder = resolve(Some(&json!("cylinder")), None, None).unwrap().unwrap();
        assert_eq!(cylinder.name, "cylinder");
        assert!(resolve(Some(&json!("barrel")), None, None).unwrap_err().contains("unknown shape \"barrel\"; shapes: box, cylinder"));
        assert!(resolve(None, None, None).unwrap().is_none());
        let padded = resolve(None, Some(&json!([1, 2, 3, 4])), None).unwrap().unwrap();
        assert_eq!((padded.padding, padded.outline.is_none()), ([1.0, 2.0, 3.0, 4.0], true));
        assert!(resolve(None, Some(&json!(-1)), None).is_err());
        assert!(resolve(None, Some(&json!([1, 2])), None).is_err());
        assert!(resolve(None, None, Some(&json!("left"))).unwrap_err().contains("one of inside, beside, none"));
        let own = resolve(Some(&json!({"outline": "<path d=\"M0 0 H{w} L{w-12} {h} H12 Z\"/>", "padding": 6})), None, None).unwrap().unwrap();
        assert_eq!((own.name.as_str(), own.padding), (OWN, [6.0; 4]));
        assert!(resolve(Some(&json!({"outline": "<script/>"})), None, None).unwrap_err().contains("<script> is not allowed"));
        assert!(resolve(Some(&json!("box")), None, None).unwrap().unwrap().is_plain());
    }

    /// Every shape of the catalogue reads, lies in its box on one, two and three rows, and keeps its fixed details:
    /// a ray from the middle of the top and of the left side meets it at the same depth on every height, but for the
    /// shapes whose outline follows the box's proportions.
    #[test]
    fn the_catalogue() {
        let proportional = ["pill", "cloud", "diamond", "circle", "hexagon"];
        for shape in catalogue() {
            let Some(outline) = &shape.outline else {
                assert_eq!(shape.name, BOX);
                continue;
            };
            let heights = [72.0, 160.0, 248.0];
            let mut depths = Vec::new();
            for h in heights {
                assert!(outline.out_of_box(216.0, h, FLAT) <= OUT_OF_BOX_TOLERANCE, "{} on {h}", shape.name);
                let body = outline.body([0.0, 0.0, 216.0, h], FLAT);
                let top = first_hit(&body, [108.0, -1.0], [0.0, 1.0]).unwrap_or_else(|| panic!("{}: top", shape.name));
                let left = first_hit(&body, [-1.0, h / 2.0], [1.0, 0.0]).unwrap_or_else(|| panic!("{}: left", shape.name));
                depths.push([top[1], left[0]]);
            }
            if !proportional.contains(&shape.name.as_str()) {
                for depth in &depths {
                    assert!((depth[0] - depths[0][0]).abs() < 1.0 && (depth[1] - depths[0][1]).abs() < 1.0, "{}: {depths:?}", shape.name);
                }
            }
        }
        assert_eq!(shape_names().len(), 14);
    }
}
