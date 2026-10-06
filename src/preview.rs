//! Preview pages with inline SVGs and a theme toggle. The SVGs are inlined whole, so hover highlighting
//! and animations work in each diagram independently.
//! `write_preview_page` puts several SVGs on one page; `write_markdown_page` renders a Markdown document
//! (a small subset: headings, paragraphs, lists, fenced code, inline code, bold, links, images) and inlines
//! every SVG image it references.

use crate::svg::escape;
use std::path::Path;

pub fn write_preview_page(svg_files: &[&Path], page_file: &Path) -> Result<(), String> {
    let mut sections = Vec::new();
    for file in svg_files {
        let svg = read(file)?;
        let title = svg
            .split("<title id=\"diagram-title\">")
            .nth(1)
            .and_then(|rest| rest.split("</title>").next())
            .map(str::to_string)
            .unwrap_or_else(|| escape(&file.display().to_string()));
        sections.push(format!(
            "<section>\n  <h2>{title}</h2>\n  <div class=\"diagram\">{svg}</div>\n</section>"
        ));
    }
    write(page_file, &page("Diagrams", &sections.join("\n")))
}

/// Markdown document as a page: the first `#` heading becomes the page title, SVG images are inlined.
pub fn write_markdown_page(markdown_file: &Path, page_file: &Path) -> Result<(), String> {
    let markdown = read(markdown_file)?;
    let folder = markdown_file.parent().unwrap_or(Path::new("."));
    let mut title = String::from("Diagrams");
    let mut body = Vec::new();
    let mut paragraph: Vec<&str> = Vec::new();
    let mut list: Vec<String> = Vec::new();
    let mut code: Option<Vec<&str>> = None;
    let flush = |paragraph: &mut Vec<&str>, list: &mut Vec<String>, body: &mut Vec<String>| {
        if !paragraph.is_empty() {
            body.push(format!("<p>{}</p>", inline(&paragraph.join(" "))));
            paragraph.clear();
        }
        if !list.is_empty() {
            let items: Vec<String> = list.iter().map(|item| format!("<li>{}</li>", inline(item))).collect();
            body.push(format!("<ul>{}</ul>", items.join("")));
            list.clear();
        }
    };
    for line in markdown.lines() {
        if let Some(lines) = code.as_mut() {
            if line.trim_start().starts_with("```") {
                body.push(format!("<pre><code>{}</code></pre>", escape(&lines.join("\n"))));
                code = None;
            } else {
                lines.push(line);
            }
            continue;
        }
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            flush(&mut paragraph, &mut list, &mut body);
            code = Some(Vec::new());
        } else if trimmed.is_empty() {
            flush(&mut paragraph, &mut list, &mut body);
        } else if let Some((level, text)) = heading(trimmed) {
            flush(&mut paragraph, &mut list, &mut body);
            if level == 1 {
                title = text.to_string();
            } else {
                body.push(format!("<h{level} id=\"{}\">{}</h{level}>", slug(text), inline(text)));
            }
        } else if let Some(item) = trimmed.strip_prefix("- ") {
            if !paragraph.is_empty() {
                flush(&mut paragraph, &mut list, &mut body);
            }
            list.push(item.to_string());
        } else if let Some((alt, target)) = image(trimmed) {
            flush(&mut paragraph, &mut list, &mut body);
            body.push(diagram(folder, alt, target)?);
        } else if !list.is_empty() {
            let last = list.len() - 1;
            list[last].push(' ');
            list[last].push_str(trimmed);
        } else {
            paragraph.push(trimmed);
        }
    }
    flush(&mut paragraph, &mut list, &mut body);
    write(page_file, &page(&title, &body.join("\n")))
}

fn read(file: &Path) -> Result<String, String> {
    std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))
}

fn write(file: &Path, content: &str) -> Result<(), String> {
    std::fs::write(file, content).map_err(|error| format!("{}: {error}", file.display()))
}

/// `#`–`######` heading: level and text.
fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.chars().take_while(|&character| character == '#').count();
    (1..=6).contains(&level).then(|| line[level..].strip_prefix(' ')).flatten().map(|text| (level, text.trim()))
}

/// A line that is only an image `![alt](target)`.
fn image(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("![")?;
    let (alt, rest) = rest.split_once("](")?;
    let target = rest.strip_suffix(')')?;
    (!target.contains(')')).then_some((alt, target))
}

/// SVG image inlined into the page; any other image stays a link to its file.
fn diagram(folder: &Path, alt: &str, target: &str) -> Result<String, String> {
    if target.ends_with(".svg") && !target.contains("://") {
        let svg = read(&folder.join(target))?;
        let svg = svg.trim_start_matches(|character: char| character != '<');
        let svg = svg.strip_prefix("<?xml").map_or(svg, |rest| rest.split_once("?>").map_or(rest, |(_, svg)| svg));
        return Ok(format!("<div class=\"diagram\">{}</div>", svg.trim()));
    }
    Ok(format!("<p><img src=\"{}\" alt=\"{}\"></p>", escape(target), escape(alt)))
}

/// Heading anchor: lowercase letters and digits joined by dashes.
fn slug(text: &str) -> String {
    let lower: String = text
        .chars()
        .map(|character| if character.is_alphanumeric() { character.to_ascii_lowercase() } else { ' ' })
        .collect();
    lower.split_whitespace().collect::<Vec<_>>().join("-")
}

/// Inline Markdown: [text](url), `code`, **bold**. Everything else is escaped.
fn inline(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('[') {
        let Some((label, after)) = rest[start + 1..].split_once("](") else { break };
        let Some((target, tail)) = after.split_once(')') else { break };
        out.push_str(&code(&rest[..start]));
        out.push_str(&format!("<a href=\"{}\">{}</a>", escape(target), code(label)));
        rest = tail;
    }
    out.push_str(&code(rest));
    out
}

fn code(text: &str) -> String {
    let mut out = String::new();
    for (index, part) in text.split('`').enumerate() {
        if index % 2 == 1 {
            out.push_str(&format!("<code>{}</code>", escape(part)));
        } else {
            out.push_str(&bold(part));
        }
    }
    out
}

fn bold(text: &str) -> String {
    let mut out = String::new();
    for (index, part) in text.split("**").enumerate() {
        if index % 2 == 1 {
            out.push_str(&format!("<strong>{}</strong>", escape(part)));
        } else {
            out.push_str(&escape(part));
        }
    }
    out
}

/// Page with a sticky header, a theme toggle and diagrams that follow the page theme.
/// The first theme is the system one; the toggle switches the page and every inline SVG.
fn page(title: &str, body: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en" data-theme="light">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
  :root {{ --page: #ffffff; --ink: #0f172a; --muted: #475569; --line: #e2e8f0; --code: #f1f5f9; --link: #0e7490; }}
  :root[data-theme="dark"] {{ --page: #020617; --ink: #e2e8f0; --muted: #94a3b8; --line: #1e293b; --code: #0f172a; --link: #22d3ee; }}
  body {{ margin: 0; background: var(--page); color: var(--ink); font-family: system-ui, sans-serif; line-height: 1.55; }}
  header {{ display: flex; align-items: center; justify-content: space-between; gap: 16px; position: sticky; top: 0; background: var(--page); padding: 12px 16px; border-bottom: 1px solid var(--line); z-index: 1; }}
  main {{ max-width: 1100px; margin: 0 auto; padding: 8px 16px 64px; }}
  h1 {{ font-size: 20px; margin: 0; }}
  h2 {{ font-size: 22px; margin: 40px 0 8px; }}
  h3 {{ font-size: 17px; margin: 28px 0 8px; }}
  p, li {{ color: var(--muted); }}
  a {{ color: var(--link); }}
  code {{ font-family: ui-monospace, "JetBrains Mono", monospace; font-size: 0.9em; background: var(--code); padding: 1px 5px; border-radius: 4px; }}
  pre {{ background: var(--code); padding: 12px 14px; border-radius: 8px; overflow-x: auto; }}
  pre code {{ padding: 0; background: none; }}
  button {{ font: inherit; padding: 6px 14px; border: 1px solid var(--line); border-radius: 6px; background: var(--page); color: var(--ink); cursor: pointer; }}
  .diagram {{ overflow-x: auto; border: 1px solid var(--line); border-radius: 8px; margin: 12px 0; }}
  .diagram svg {{ display: block; max-width: 100%; height: auto; }}
</style>
</head>
<body>
<header>
  <h1>{title}</h1>
  <button id="theme" type="button">Dark theme</button>
</header>
<main>
{body}
</main>
<script>
  var button = document.getElementById('theme');
  function applyTheme(theme) {{
    document.documentElement.setAttribute('data-theme', theme);
    document.querySelectorAll('.diagram > svg').forEach(function (svg) {{ svg.setAttribute('data-theme', theme); }});
    button.textContent = theme === 'dark' ? 'Light theme' : 'Dark theme';
  }}
  button.addEventListener('click', function () {{
    applyTheme(document.documentElement.getAttribute('data-theme') === 'dark' ? 'light' : 'dark');
  }});
  applyTheme(window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light');
</script>
</body>
</html>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_inline_markdown() {
        assert_eq!(
            inline("Use `a<b` and **bold** [docs](spec.md)."),
            "Use <code>a&lt;b</code> and <strong>bold</strong> <a href=\"spec.md\">docs</a>."
        );
        assert_eq!(inline("[`spec.md`](spec.md)"), "<a href=\"spec.md\"><code>spec.md</code></a>");
        assert_eq!(heading("## 9. Flows"), Some((2, "9. Flows")));
        assert_eq!(heading("#tag"), None);
        assert_eq!(image("![Fans](examples/08-fans.svg)"), Some(("Fans", "examples/08-fans.svg")));
        assert_eq!(slug("`left-to-right`"), "left-to-right");
    }
}
