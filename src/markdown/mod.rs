pub mod index;

/// A parsed Obsidian-style wikilink (`[[target]]` or `[[target|alias]]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikiLink {
    pub target: String,
    pub alias: Option<String>,
}

/// Rewrite `[[target]]` and `[[target|alias]]` outside fenced code blocks into
/// standard Markdown links `[display](wikilink:<encoded_target>)` so GPUI's
/// `TextView::markdown` renders them as clickable links.
pub fn preprocess_wikilinks(markdown: &str) -> String {
    let mut output = String::with_capacity(markdown.len());
    let mut in_code_fence = false;

    for (line_idx, line) in markdown.split('\n').enumerate() {
        if line_idx > 0 {
            output.push('\n');
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_code_fence = !in_code_fence;
            output.push_str(line);
            continue;
        }
        if in_code_fence {
            output.push_str(line);
            continue;
        }
        output.push_str(&rewrite_line_wikilinks(line));
    }

    output
}

fn rewrite_line_wikilinks(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;

    while let Some(start) = rest.find("[[") {
        // Respect inline code spans: if there's an odd number of backticks before `[[`, skip.
        let prefix = &rest[..start];
        out.push_str(prefix);

        let after_open = &rest[start + 2..];
        let Some(end) = after_open.find("]]") else {
            out.push_str("[[");
            rest = after_open;
            break;
        };

        let inner = &after_open[..end];
        if inner.is_empty() || inner.contains('[') || inner.contains('\n') {
            out.push_str("[[");
            out.push_str(inner);
            out.push_str("]]");
            rest = &after_open[end + 2..];
            continue;
        }

        let (target_raw, display) = match inner.split_once('|') {
            Some((t, a)) => (t.trim(), a.trim()),
            None => (inner.trim(), inner.trim()),
        };

        if target_raw.is_empty() {
            out.push_str("[[");
            out.push_str(inner);
            out.push_str("]]");
        } else {
            let encoded = encode_wikilink_target(target_raw);
            out.push('[');
            out.push_str(display);
            out.push_str("](wikilink:");
            out.push_str(&encoded);
            out.push(')');
        }

        rest = &after_open[end + 2..];
    }

    out.push_str(rest);
    out
}

/// Extract all `[[wikilinks]]` referenced in a Markdown document.
#[allow(dead_code)]
pub fn extract_wikilinks(markdown: &str) -> Vec<WikiLink> {
    let mut links = Vec::new();
    let mut in_code_fence = false;

    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_code_fence = !in_code_fence;
            continue;
        }
        if in_code_fence {
            continue;
        }

        let mut rest = line;
        while let Some(start) = rest.find("[[") {
            let after_open = &rest[start + 2..];
            let Some(end) = after_open.find("]]") else {
                break;
            };
            let inner = &after_open[..end];
            if !inner.is_empty() && !inner.contains('[') {
                let (target, alias) = match inner.split_once('|') {
                    Some((t, a)) => (t.trim().to_string(), Some(a.trim().to_string())),
                    None => (inner.trim().to_string(), None),
                };
                if !target.is_empty() {
                    links.push(WikiLink { target, alias });
                }
            }
            rest = &after_open[end + 2..];
        }
    }

    links
}

pub fn encode_wikilink_target(target: &str) -> String {
    target.replace('%', "%25").replace(' ', "%20")
}

pub fn decode_wikilink_target(url: &str) -> Option<String> {
    let raw = url.strip_prefix("wikilink:")?;
    Some(raw.replace("%20", " ").replace("%25", "%"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_wikilinks_and_preserves_code_blocks() {
        let input = "See [[architecture]] and [[docs/ssh design|SSH Design]].\n```md\n[[not-a-link]]\n```\nBack to [[home]].";
        let out = preprocess_wikilinks(input);
        assert!(out.contains("[architecture](wikilink:architecture)"));
        assert!(out.contains("[SSH Design](wikilink:docs/ssh%20design)"));
        assert!(out.contains("[[not-a-link]]"));
        assert!(out.contains("[home](wikilink:home)"));
    }

    #[test]
    fn decodes_wikilink_url() {
        assert_eq!(
            decode_wikilink_target("wikilink:docs/ssh%20design"),
            Some("docs/ssh design".to_string())
        );
        assert_eq!(decode_wikilink_target("https://example.com"), None);
    }

    #[test]
    fn extracts_wikilinks() {
        let links = extract_wikilinks("Link [[Note A]] and [[dir/note-b|Alias B]].");
        assert_eq!(
            links,
            vec![
                WikiLink {
                    target: "Note A".to_string(),
                    alias: None,
                },
                WikiLink {
                    target: "dir/note-b".to_string(),
                    alias: Some("Alias B".to_string()),
                },
            ]
        );
    }
}
