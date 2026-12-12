use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use globset::{GlobBuilder, GlobMatcher};

use crate::{GitError, Result};

/// Returns the subset of `paths` whose last matching CODEOWNERS rule names `current_user_login`
/// directly or through a team slug.
pub fn codeowners_owned_paths<'a>(
    repository_path: &Path,
    paths: impl IntoIterator<Item = &'a str>,
    current_user_login: &str,
) -> Result<HashSet<String>> {
    let Some(codeowners_path) = codeowners_path(repository_path) else {
        return Ok(HashSet::new());
    };
    let contents = fs::read_to_string(&codeowners_path).map_err(|source| GitError::ReadFile {
        path: codeowners_path,
        source,
    })?;
    let rules = parse_codeowners_rules(&contents, current_user_login);
    if rules.is_empty() {
        return Ok(HashSet::new());
    }

    Ok(paths
        .into_iter()
        .filter(|path| {
            rules
                .iter()
                .rev()
                .find(|rule| rule.pattern.matches(path))
                .is_some_and(|rule| rule.owned_by_current_user)
        })
        .map(str::to_string)
        .collect())
}

fn codeowners_path(repository_path: &Path) -> Option<PathBuf> {
    [
        repository_path.join(".github").join("CODEOWNERS"),
        repository_path.join("CODEOWNERS"),
        repository_path.join("docs").join("CODEOWNERS"),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

#[derive(Clone, Debug)]
struct CodeownersRule {
    pattern: CodeownersPattern,
    owned_by_current_user: bool,
}

/// A CODEOWNERS path pattern, matched the way GitHub documents it.
#[derive(Clone, Debug)]
struct CodeownersPattern {
    glob: GlobMatcher,
    /// `docs/` names a directory, so it matches what is under it but not a file named `docs`.
    directory_only: bool,
    /// Unlike gitignore, GitHub's `docs/*` owns the files directly in `docs`, not nested ones.
    direct_children_only: bool,
}

impl CodeownersPattern {
    fn parse(pattern: &str) -> Option<Self> {
        let directory_only = pattern.ends_with('/');
        let pattern = pattern.trim_end_matches('/');
        // A slash anywhere but at the end anchors the pattern to the repository root.
        let anchored = pattern.contains('/');
        let direct_children_only = pattern.ends_with("/*");
        let pattern = pattern.trim_start_matches('/');
        if pattern.is_empty() {
            return None;
        }
        let glob = if anchored {
            pattern.to_string()
        } else {
            format!("**/{pattern}")
        };
        let glob = GlobBuilder::new(&glob)
            .literal_separator(true)
            .build()
            .ok()?
            .compile_matcher();
        Some(Self {
            glob,
            directory_only,
            direct_children_only,
        })
    }

    /// A pattern that matches a directory owns everything under it.
    fn matches(&self, path: &str) -> bool {
        if self.direct_children_only {
            return self.glob.is_match(path);
        }
        let mut parent_directories = path.match_indices('/').map(|(index, _)| &path[..index]);
        (!self.directory_only && self.glob.is_match(path))
            || parent_directories.any(|directory| self.glob.is_match(directory))
    }
}

fn parse_codeowners_rules(contents: &str, current_user_login: &str) -> Vec<CodeownersRule> {
    contents
        .lines()
        .filter_map(|line| parse_codeowners_rule(line, current_user_login))
        .collect()
}

/// Skips comments, blank lines and patterns that are not valid globs, as GitHub does.
fn parse_codeowners_rule(line: &str, current_user_login: &str) -> Option<CodeownersRule> {
    let line = line.split('#').next().unwrap_or_default().trim();
    let mut parts = line.split_whitespace();
    let pattern = CodeownersPattern::parse(parts.next()?)?;
    let owned_by_current_user =
        parts.any(|owner| codeowner_matches_user(owner, current_user_login));

    Some(CodeownersRule {
        pattern,
        owned_by_current_user,
    })
}

fn codeowner_matches_user(owner: &str, current_user_login: &str) -> bool {
    let owner = owner.trim().trim_start_matches('@');
    owner == current_user_login
        || owner
            .rsplit('/')
            .next()
            .map(|segment| segment == current_user_login)
            .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_user_and_team_ownership() {
        let rules = parse_codeowners_rules(
            r#"
            # ignored
            *.rs @acme/octocat
            docs/ @someone-else
            "#,
            "octocat",
        );

        let ownership: Vec<bool> = rules
            .iter()
            .map(|rule| rule.owned_by_current_user)
            .collect();
        assert_eq!(ownership, vec![true, false]);
        assert!(rules[0].pattern.matches("src/lib.rs"));
        assert!(rules[1].pattern.matches("docs/guide.md"));
    }

    #[test]
    fn matches_codeowners_patterns_against_paths() {
        assert!(matches("*.rs", "crates/ui/src/lib.rs"));
        assert!(matches("docs/", "docs/guide.md"));
        assert!(matches("crates/ui", "crates/ui/src/lib.rs"));
        assert!(!matches("docs/", "src/docs.rs"));
    }

    #[test]
    fn crafted_patterns_match_in_linear_time() {
        let file_name = format!("{}.b", "a".repeat(64));
        assert!(!matches(&"*a".repeat(32), &file_name));
    }

    fn matches(pattern: &str, path: &str) -> bool {
        CodeownersPattern::parse(pattern).is_some_and(|pattern| pattern.matches(path))
    }

    // The examples from GitHub's CODEOWNERS documentation.
    #[test]
    fn matches_like_github() {
        let cases = [
            ("*", "README.md", true),
            ("*", "src/lib.rs", true),
            ("*.js", "src/app.js", true),
            ("*.js", "src/app.jsx", false),
            ("/build/logs/", "build/logs/run.txt", true),
            ("/build/logs/", "build/logs/nested/run.txt", true),
            ("/build/logs/", "src/build/logs/run.txt", false),
            ("docs/*", "docs/getting-started.md", true),
            ("docs/*", "docs/build-app/troubleshooting.md", false),
            ("apps/", "apps/main.rs", true),
            ("apps/", "src/apps/main.rs", true),
            ("apps/", "apps", false),
            ("/docs/", "docs/guide.md", true),
            ("/docs/", "src/docs/guide.md", false),
            ("**/logs", "logs/run.txt", true),
            ("**/logs", "deeply/nested/logs/run.txt", true),
            ("/apps/github", "apps/github/main.rs", true),
            ("/apps/github", "apps/githubber.rs", false),
            ("src/*.rs", "src/nested/lib.rs", false),
        ];
        for (pattern, path, expected) in cases {
            assert_eq!(matches(pattern, path), expected, "{pattern} against {path}");
        }
    }

    #[test]
    fn later_rules_override_earlier_ownership() {
        let root = std::env::temp_dir().join(format!("harbor-codeowners-{}", std::process::id()));
        fs::create_dir_all(root.join(".github")).expect("create fixture");
        fs::write(
            root.join(".github/CODEOWNERS"),
            "*.rs @octocat\ncrates/vendor/ @someone-else\n",
        )
        .expect("write CODEOWNERS");

        let owned = codeowners_owned_paths(
            &root,
            ["src/lib.rs", "crates/vendor/lib.rs", "README.md"],
            "octocat",
        )
        .expect("read CODEOWNERS");

        assert_eq!(owned, HashSet::from(["src/lib.rs".to_string()]));
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn missing_codeowners_owns_nothing() {
        let owned = codeowners_owned_paths(Path::new("/nonexistent"), ["src/lib.rs"], "octocat")
            .expect("missing file is not an error");
        assert!(owned.is_empty());
    }
}
