use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

/// In-memory index of all Markdown notes in the active vault.
///
/// Powers `[[wikilink]]` resolution and the `Ctrl/Cmd+O` Quick Switcher.
#[derive(Debug, Clone, Default)]
pub struct VaultIndex {
    paths: Vec<String>,
}

impl VaultIndex {
    pub fn set_paths(&mut self, paths: Vec<String>) {
        self.paths = paths;
    }

    pub fn clear(&mut self) {
        self.paths.clear();
    }

    /// Resolve an Obsidian-style wikilink target (e.g. `architecture` or `docs/ssh-design`)
    /// to an existing vault-relative `.md` path, if present.
    pub fn resolve_wikilink(&self, target: &str) -> Option<String> {
        let clean = target
            .split('#')
            .next()
            .unwrap_or(target)
            .trim()
            .replace('\\', "/");
        if clean.is_empty() {
            return None;
        }

        let target_lower = clean.to_lowercase();
        let target_with_md = if target_lower.ends_with(".md") || target_lower.ends_with(".markdown")
        {
            target_lower.clone()
        } else {
            format!("{target_lower}.md")
        };

        // 1. Exact vault-relative path match (case-insensitive).
        if let Some(found) = self
            .paths
            .iter()
            .find(|p| p.to_lowercase() == target_lower || p.to_lowercase() == target_with_md)
        {
            return Some(found.clone());
        }

        // 2. Suffix path match (e.g. `daily/2026` matching `notes/daily/2026.md`).
        let suffix_slash = format!("/{target_with_md}");
        if let Some(found) = self
            .paths
            .iter()
            .find(|p| p.to_lowercase().ends_with(&suffix_slash))
        {
            return Some(found.clone());
        }

        // 3. Stem / filename match (e.g. `[[architecture]]` matching `docs/architecture.md`).
        let target_stem = target_lower
            .strip_suffix(".md")
            .or_else(|| target_lower.strip_suffix(".markdown"))
            .unwrap_or(&target_lower);

        self.paths
            .iter()
            .find(|p| {
                let fname = p.rsplit('/').next().unwrap_or(p).to_lowercase();
                let stem = fname
                    .strip_suffix(".md")
                    .or_else(|| fname.strip_suffix(".markdown"))
                    .unwrap_or(&fname);
                stem == target_stem
            })
            .cloned()
    }

    /// Fuzzy-search all indexed vault paths using `nucleo-matcher`.
    pub fn fuzzy_search(&self, query: &str, limit: usize) -> Vec<String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return self.paths.iter().take(limit).cloned().collect();
        }

        let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
        let pattern = Pattern::parse(trimmed, CaseMatching::Ignore, Normalization::Smart);
        let mut buf = Vec::new();

        let mut scored: Vec<(u32, &String)> = self
            .paths
            .iter()
            .filter_map(|path| {
                let score = pattern.score(Utf32Str::new(path, &mut buf), &mut matcher)?;
                Some((score, path))
            })
            .collect();

        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.len().cmp(&b.1.len())));
        scored
            .into_iter()
            .take(limit)
            .map(|(_, p)| p.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_wikilinks_by_path_and_stem() {
        let mut idx = VaultIndex::default();
        idx.set_paths(vec![
            "README.md".to_string(),
            "docs/architecture.md".to_string(),
            "notes/daily/2026-12-26.md".to_string(),
        ]);

        assert_eq!(
            idx.resolve_wikilink("architecture").as_deref(),
            Some("docs/architecture.md")
        );
        assert_eq!(
            idx.resolve_wikilink("docs/architecture#overview")
                .as_deref(),
            Some("docs/architecture.md")
        );
        assert_eq!(
            idx.resolve_wikilink("daily/2026-12-26").as_deref(),
            Some("notes/daily/2026-12-26.md")
        );
        assert_eq!(idx.resolve_wikilink("nonexistent"), None);
    }

    #[test]
    fn fuzzy_searches_vault_paths() {
        let mut idx = VaultIndex::default();
        idx.set_paths(vec![
            "README.md".to_string(),
            "docs/architecture.md".to_string(),
            "docs/ssh-design.md".to_string(),
            "notes/todo.md".to_string(),
        ]);

        let hits = idx.fuzzy_search("ssh", 10);
        assert_eq!(hits, vec!["docs/ssh-design.md"]);

        let all = idx.fuzzy_search("", 2);
        assert_eq!(all.len(), 2);
    }
}
