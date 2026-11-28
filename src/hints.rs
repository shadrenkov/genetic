//! Hints of every element: a hint is a string of HTML. The engine forbids only what runs code or reaches out of the
//! block into the page that holds the picture; anything else is the author's. It gives the HTML the picture carries,
//! with the paragraphs of a plain hint, and the visible text of a hint for the tooltip of draw.io.

/// Tags a hint may not hold: they run code, embed another document, or act on the whole page — its styles, its
/// address, its reload — or, in SVG, set an event or a link on another element.
const FORBIDDEN: [&str; 15] = [
    "script", "style", "link", "meta", "base", "iframe", "frame", "frameset", "object", "embed", "applet", "portal",
    "fencedframe", "set", "animate",
];
/// Attributes a hint may not hold, besides those of events, which start with `on`.
const FORBIDDEN_ATTRIBUTES: [&str; 1] = ["srcdoc"];
const EVENT_PREFIX: &str = "on";
/// Schemes of an address that runs code: no attribute value may hold one.
const SCRIPT_SCHEMES: [&str; 2] = ["javascript:", "vbscript:"];
/// Tags of blocks: a hint that holds none is plain, and an empty line in it starts a paragraph.
const BLOCKS: [&str; 26] = [
    "p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "dl", "dt", "dd", "table", "tr", "blockquote",
    "pre", "hr", "section", "article", "header", "footer", "figure", "details", "address",
];
/// Tags that start a line of the visible text, and end it when they close.
const LINES: [&str; 19] = [
    "p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "dl", "dt", "dd", "table", "tr", "blockquote",
    "pre", "figure",
];
/// Tags that hold nothing and close nothing.
const VOID: [&str; 13] = ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"];
/// What stands between a key of a key-value list and its value, and between the cells of a row, in the visible text.
const KEY_END: &str = ": ";
const CELL_GAP: &str = " | ";
const BULLET: &str = "• ";

/// A piece of the source of a hint, as a browser reads it.
enum Piece<'a> {
    Text(&'a str),
    /// An opening tag: its name in lower case and its attributes, names in lower case, values as written.
    Open(String, Vec<(String, &'a str)>),
    Close(String),
}

/// The pieces of a hint. A comment, a doctype and the like are left out; a `<` that starts no tag is text. A tag cut
/// off by the end of the hint is still a tag.
fn pieces(hint: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut rest = hint;
    let mut text = 0;
    while let Some(at) = rest[text..].find('<').map(|at| at + text) {
        let after = &rest[at + 1..];
        let next = after.chars().next();
        let closing = next == Some('/') && after[1..].starts_with(|c: char| c.is_ascii_alphabetic());
        if !(closing || next.is_some_and(|c| c.is_ascii_alphabetic() || c == '!' || c == '?')) {
            text = at + 1;
            continue;
        }
        if at > 0 {
            out.push(Piece::Text(&rest[..at]));
        }
        rest = if next == Some('!') || next == Some('?') {
            skip_comment(after)
        } else if closing {
            let end = after.find('>').map_or(after.len(), |end| end + 1);
            out.push(Piece::Close(name(&after[1..]).0));
            &after[end..]
        } else {
            let (name, tail) = name(after);
            let (attributes, tail) = attributes(tail);
            out.push(Piece::Open(name, attributes));
            tail
        };
        text = 0;
    }
    if !rest.is_empty() {
        out.push(Piece::Text(rest));
    }
    out
}

/// What follows a comment, a doctype or a processing instruction that starts after `<`.
fn skip_comment(after: &str) -> &str {
    if let Some(body) = after.strip_prefix("!--") {
        if let Some(rest) = body.strip_prefix('>').or_else(|| body.strip_prefix("->")) {
            return rest;
        }
        let end = [body.find("-->").map(|at| at + 3), body.find("--!>").map(|at| at + 4)].into_iter().flatten().min();
        return &body[end.unwrap_or(body.len())..];
    }
    &after[after.find('>').map_or(after.len(), |end| end + 1)..]
}

/// The name of a tag, in lower case, and what follows it.
fn name(source: &str) -> (String, &str) {
    let end = source.find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>').unwrap_or(source.len());
    (source[..end].to_ascii_lowercase(), &source[end..])
}

/// The attributes of a tag up to its `>`, and what follows it.
fn attributes(mut rest: &str) -> (Vec<(String, &str)>, &str) {
    let mut out = Vec::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        match rest.chars().next() {
            None => return (out, rest),
            Some('>') => return (out, &rest[1..]),
            _ => {}
        }
        // A name may start with `=`; it ends at white space, `/`, `>` or `=`.
        let end = rest[1..].find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>' || c == '=').map_or(rest.len(), |end| end + 1);
        let attribute = rest[..end].to_ascii_lowercase();
        rest = &rest[end..];
        let after = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let mut value = "";
        if let Some(after) = after.strip_prefix('=') {
            let after = after.trim_start_matches(|c: char| c.is_ascii_whitespace());
            (value, rest) = match after.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    let end = after[1..].find(quote).map_or(after.len(), |end| end + 1);
                    (&after[1..end], &after[(end + 1).min(after.len())..])
                }
                _ => after.split_at(after.find(|c: char| c.is_ascii_whitespace() || c == '>').unwrap_or(after.len())),
            };
        }
        out.push((attribute, value));
    }
}

/// An attribute value as a browser reads an address in it: entities decoded, white space and control characters
/// left out, in lower case.
fn address(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(character) = rest.chars().next() {
        let (character, length) = if character == '&' { entity(rest) } else { (Some(character), character.len_utf8()) };
        if let Some(character) = character.filter(|c| !c.is_whitespace() && !c.is_control()) {
            out.extend(character.to_lowercase());
        }
        rest = &rest[length..];
    }
    out
}

/// What a hint may not hold: the forbidden tag, attribute or address it holds first, as an error. The error says
/// what a hint takes.
pub fn check(hint: &str) -> Result<(), String> {
    if hint.trim().is_empty() {
        return Err("hint is empty".to_string());
    }
    let why = "a hint takes any HTML but what runs code or reaches out of the hint into the page";
    for piece in pieces(hint) {
        let Piece::Open(name, attributes) = piece else { continue };
        if FORBIDDEN.contains(&name.as_str()) {
            return Err(format!("hint: <{name}> is not allowed; {why}"));
        }
        for (attribute, value) in attributes {
            if attribute.starts_with(EVENT_PREFIX) || FORBIDDEN_ATTRIBUTES.contains(&attribute.as_str()) {
                return Err(format!("hint: <{name}> takes no attribute {attribute}; {why}"));
            }
            let address = address(value);
            if let Some(scheme) = SCRIPT_SCHEMES.iter().find(|scheme| address.contains(*scheme)) {
                return Err(format!("hint: <{name} {attribute}> holds {scheme}; {why}"));
            }
        }
    }
    Ok(())
}

/// The HTML a picture carries for a hint: a plain hint — one without a tag of a block — as paragraphs, an empty line
/// starting the next; any other hint as it is.
pub fn html(hint: &str) -> String {
    let blocks = pieces(hint).iter().any(|piece| matches!(piece, Piece::Open(name, _) if BLOCKS.contains(&name.as_str())));
    if blocks {
        return hint.to_string();
    }
    let mut paragraphs: Vec<String> = vec![String::new()];
    for line in hint.lines() {
        if line.trim().is_empty() {
            if !paragraphs.last().unwrap().is_empty() {
                paragraphs.push(String::new());
            }
            continue;
        }
        let paragraph = paragraphs.last_mut().unwrap();
        if !paragraph.is_empty() {
            paragraph.push('\n');
        }
        paragraph.push_str(line);
    }
    paragraphs.iter().filter(|paragraph| !paragraph.is_empty()).map(|paragraph| format!("<p>{paragraph}</p>")).collect()
}

/// The visible text of a hint, for a tooltip that shows plain text: each block on its line, a key of a key-value
/// list before its value, a list item after a bullet, the cells of a table row joined, a rule as an empty line, the
/// paragraphs of a plain hint apart; other runs of white space are one space but in `<pre>`. Images and other
/// elements without text show nothing.
pub fn text(hint: &str) -> String {
    let mut out = String::new();
    let mut pre = 0usize;
    for piece in pieces(&html(hint)) {
        match piece {
            Piece::Open(name, _) => {
                pre += usize::from(name == "pre");
                open(&mut out, &name);
            }
            Piece::Close(name) => {
                pre = pre.saturating_sub(usize::from(name == "pre"));
                close(&mut out, &name);
            }
            Piece::Text(mut rest) => {
                while let Some(character) = rest.chars().next() {
                    let (character, length) = if character == '&' { entity(rest) } else { (Some(character), character.len_utf8()) };
                    match character {
                        Some(character) if pre > 0 || !character.is_whitespace() => out.push(character),
                        Some(_) if !out.is_empty() && !out.ends_with([' ', '\n']) => out.push(' '),
                        Some(_) => {}
                        None => out.push_str(&rest[..length]),
                    }
                    rest = &rest[length..];
                }
            }
        }
    }
    let lines: Vec<&str> = out.lines().map(str::trim).collect();
    lines.join("\n").trim().to_string()
}

/// The character an `&` starts and the length of its source: a numeric reference, an entity of XML or one of a few
/// of HTML. `None` for a name the engine does not know, which stays as it is written; an `&` that starts no
/// `&name;` is itself.
fn entity(rest: &str) -> (Option<char>, usize) {
    let name = rest[1..].split(';').next().filter(|name| rest[1..].len() > name.len());
    let Some(name) = name.filter(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '#')) else {
        return (Some('&'), 1);
    };
    let number = match name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => name.strip_prefix('#').and_then(|decimal| decimal.parse().ok()),
    };
    let character = match name.to_ascii_lowercase().as_str() {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{a0}'),
        "colon" => Some(':'),
        "tab" => Some('\t'),
        "newline" => Some('\n'),
        "mdash" => Some('—'),
        "ndash" => Some('–'),
        "middot" => Some('·'),
        "hellip" => Some('…'),
        _ => number.and_then(char::from_u32),
    };
    (character, name.len() + 2)
}

/// A new line of the visible text, unless one has just begun.
fn line(out: &mut String) {
    out.truncate(out.trim_end_matches([' ', '\t']).len());
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

/// The visible text at an opening tag.
fn open(out: &mut String, name: &str) {
    match name {
        "br" => {
            out.truncate(out.trim_end_matches(' ').len());
            out.push('\n');
        }
        "hr" => {
            line(out);
            out.push('\n');
        }
        "dd" if out.ends_with(KEY_END) => {}
        "th" | "td" if !out.is_empty() && !out.ends_with('\n') => {
            out.truncate(out.trim_end().len());
            out.push_str(CELL_GAP);
        }
        _ if LINES.contains(&name) => {
            line(out);
            if name == "li" {
                out.push_str(BULLET);
            }
        }
        _ => {}
    }
}

/// The visible text at a closing tag.
fn close(out: &mut String, name: &str) {
    if name == "dt" {
        out.truncate(out.trim_end().len());
        out.push_str(KEY_END);
    } else if LINES.contains(&name) && !VOID.contains(&name) {
        line(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_hint_is_paragraphs() {
        assert_eq!(html("one <b>two</b>\nthree\n\n \n&four & more"), "<p>one <b>two</b>\nthree</p><p>&four & more</p>");
        assert_eq!(text("one <b>two</b>\nthree\n\n&four & more"), "one two three\n&four & more");
        let card = "<h4>A</h4>\n\n<p>b</p>";
        assert_eq!(html(card), card);
        assert!(check(" \n ").is_err());
        assert!(check("<b></b>").is_ok());
    }

    #[test]
    fn blocks_stand_on_their_lines() {
        let card = "<h4 class=x>Repair</h4><p><b>Late</b> &#183; 60&#x25;&nbsp;<span style=\"color:red\">now</span></p>\
                    <dl><dt>Task</dt><dd><code>ABC-1</code></dd></dl><hr/><img src=\"a.png\" alt=\"pier\">\
                    <ul><li>one<li>two</ul><table><tr><th colspan=\"2\">Pier</th><td rowspan='1'>3</td></tr></table>\
                    <pre>a  b\n c</pre>Tail<br>end &unknown; <!-- <b>gone</b> --> a < b";
        assert_eq!(text(card), "Repair\nLate · 60% now\nTask: ABC-1\n\n• one\n• two\nPier | 3\na  b\nc\nTail\nend &unknown; a < b");
    }

    #[test]
    fn only_what_runs_or_reaches_out_is_an_error() {
        let error = |hint: &str| check(hint).unwrap_err();
        assert!(check("<p class=\"x\" style='background:var(--done-fill)' data-a=1>a<img src=\"https://a/b.png\"></p><a href=\"https://a\">a</a><svg><rect/></svg><p>open").is_ok());
        assert!(error("<SCRIPT>x</SCRIPT>").contains("<script> is not allowed"));
        assert!(error("<svg><script>x").contains("<script> is not allowed"));
        assert!(error("a <style>p{}</style>").contains("<style> is not allowed"));
        for tag in ["link", "meta", "base", "iframe", "object", "embed", "set", "animate"] {
            assert!(error(&format!("<{tag} x>")).contains(&format!("<{tag}> is not allowed")));
        }
        assert!(error("<img src=x onerror=alert(1)>").contains("<img> takes no attribute onerror"));
        assert!(error("<img/onError=1 src=x>").contains("no attribute onerror"));
        assert!(error("<p title=\"a>b\" onclick=1>").contains("no attribute onclick"));
        assert!(error("<iframe srcdoc=x>").contains("<iframe>"));
        assert!(error("<div srcdoc=x>").contains("no attribute srcdoc"));
        assert!(error("<a href=\" JaVa&#x09;script&colon;x\">").contains("holds javascript:"));
        assert!(error("<a href='vbscript:x'>").contains("vbscript:"));
        // What a browser does not read as a tag is text.
        assert!(check("a < b, <3, <!-- <script> -->, &lt;script&gt;").is_ok());
    }
}
