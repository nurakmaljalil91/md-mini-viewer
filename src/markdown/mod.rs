pub mod index;

/// A parsed Obsidian-style wikilink (`[[target]]` or `[[target|alias]]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikiLink {
    pub target: String,
    pub alias: Option<String>,
}

/// Strip leading YAML frontmatter (`---` ... `---` or `...`) for Preview mode.
///
/// Leaves horizontal rules (`---`) that appear later in the document untouched,
/// and leaves unclosed frontmatter blocks untouched.
pub fn strip_frontmatter(markdown: &str) -> &str {
    let trimmed_bom = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);

    let after_open = if let Some(rest) = trimmed_bom.strip_prefix("---\r\n") {
        rest
    } else if let Some(rest) = trimmed_bom.strip_prefix("---\n") {
        rest
    } else {
        return markdown;
    };

    let mut offset = 0;
    for line in after_open.split_inclusive('\n') {
        let bare = line.trim_end_matches(&['\r', '\n'][..]).trim();
        offset += line.len();
        if bare == "---" || bare == "..." {
            return after_open[offset..].trim_start_matches(&['\r', '\n'][..]);
        }
    }

    // Handle closing delimiter on the final line without trailing newline.
    let last = after_open.trim_end_matches(&['\r', '\n'][..]).trim();
    if last == "---" || last == "..." {
        return "";
    }

    markdown
}

/// Prepare Markdown for Preview mode: hide YAML frontmatter and rewrite `[[wikilinks]]`.
pub fn prepare_preview_markdown(markdown: &str) -> String {
    preprocess_wikilinks(strip_frontmatter(markdown))
}

/// Derive an Obsidian-style note title from a vault-relative path (filename without `.md`).
pub fn note_display_title(path: &str) -> String {
    let filename = path.rsplit('/').next().unwrap_or(path);
    filename
        .strip_suffix(".md")
        .or_else(|| filename.strip_suffix(".MD"))
        .or_else(|| filename.strip_suffix(".markdown"))
        .or_else(|| filename.strip_suffix(".MARKDOWN"))
        .unwrap_or(filename)
        .to_string()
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
    fn strips_yaml_frontmatter_only_at_start() {
        let with_fm = "---\ntitle: My Note\ntags: [a, b]\n---\n\n# Heading\nBody";
        assert_eq!(strip_frontmatter(with_fm), "# Heading\nBody");

        let crlf_fm = "---\r\ntitle: CRLF\r\n---\r\nBody";
        assert_eq!(strip_frontmatter(crlf_fm), "Body");

        let with_hr = "# Heading\n\n---\n\nAfter rule";
        assert_eq!(strip_frontmatter(with_hr), with_hr);

        let unclosed = "---\ntitle: Unclosed\nBody";
        assert_eq!(strip_frontmatter(unclosed), unclosed);
    }

    #[test]
    fn derives_note_display_title() {
        assert_eq!(
            note_display_title("notes/daily/2026-12-26.md"),
            "2026-12-26"
        );
        assert_eq!(note_display_title("README.md"), "README");
        assert_eq!(note_display_title("plain.txt"), "plain.txt");
    }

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
