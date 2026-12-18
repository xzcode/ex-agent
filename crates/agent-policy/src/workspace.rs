use std::path::{Component, Path, PathBuf};

/// A checked workspace name is not a file descriptor or sandbox. Future file
/// executors must use race-resistant handles at execution time; M20 denies them.
#[derive(Clone, Debug)]
pub struct WorkspaceBoundary {
    root: PathBuf,
}
impl WorkspaceBoundary {
    pub fn new(root: impl AsRef<Path>) -> Result<Self, String> {
        let root = root
            .as_ref()
            .canonicalize()
            .map_err(|_| "workspace root does not exist or is inaccessible")?;
        if !root.is_dir() {
            return Err("workspace root is not a directory".into());
        }
        Ok(Self { root })
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn resolve(&self, requested: &str, allow_missing_leaf: bool) -> Result<PathBuf, String> {
        let root_metadata = std::fs::symlink_metadata(&self.root)
            .map_err(|_| "workspace root is missing or inaccessible")?;
        if root_metadata.file_type().is_symlink() || !root_metadata.is_dir() {
            return Err("workspace root was replaced or is not a directory".into());
        }
        if requested.is_empty() || requested.contains(['\0', '\\']) {
            return Err("invalid workspace path".into());
        }
        let requested = Path::new(requested);
        if requested
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::Prefix(_)))
        {
            return Err("workspace traversal is denied".into());
        }
        let relative = if requested.is_absolute() {
            requested
                .strip_prefix(&self.root)
                .map_err(|_| "path is outside the workspace")?
        } else {
            requested
        };
        let components: Vec<_> = relative
            .components()
            .filter(|part| !matches!(part, Component::CurDir))
            .collect();
        let mut checked = self.root.clone();
        for (index, component) in components.iter().enumerate() {
            let Component::Normal(name) = component else {
                return Err("invalid workspace path component".into());
            };
            checked.push(name);
            match std::fs::symlink_metadata(&checked) {
                Ok(metadata) => {
                    // Reject even symlinks pointing inside the root. Resolving one
                    // now does not keep a later open safe from path substitution.
                    if metadata.file_type().is_symlink() {
                        return Err("workspace symbolic links are denied".into());
                    }
                    if index + 1 < components.len() && !metadata.is_dir() {
                        return Err("workspace parent is not a directory".into());
                    }
                }
                Err(error)
                    if error.kind() == std::io::ErrorKind::NotFound
                        && allow_missing_leaf
                        && index + 1 == components.len() => {}
                Err(_) => return Err("workspace path is missing or inaccessible".into()),
            }
        }
        if !checked.starts_with(&self.root) {
            return Err("path is outside the workspace".into());
        }
        Ok(checked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    fn workspace() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "ex-agent-workspace-boundary-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(path.join("child")).unwrap();
        path
    }
    #[test]
    fn traversal_absolute_escape_and_missing_parent_fail() {
        let root = workspace();
        let boundary = WorkspaceBoundary::new(&root).unwrap();
        assert_eq!(
            boundary.resolve("child/new.txt", true).unwrap(),
            root.join("child/new.txt")
        );
        for path in [
            "../escape",
            "child/../escape",
            "/etc/passwd",
            "missing/new.txt",
            "child\\..\\escape",
        ] {
            assert!(boundary.resolve(path, true).is_err(), "{path}");
        }
        assert!(boundary.resolve("child/new.txt", false).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn symlinks_inside_and_outside_workspace_are_rejected() {
        let root = workspace();
        let outside = workspace();
        std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
        std::os::unix::fs::symlink(root.join("child"), root.join("inside")).unwrap();
        let boundary = WorkspaceBoundary::new(&root).unwrap();
        assert!(boundary.resolve("escape/new", true).is_err());
        assert!(boundary.resolve("inside/new", true).is_err());
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(outside).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn replacing_workspace_root_with_symlink_is_rejected() {
        let root = workspace();
        let outside = workspace();
        let boundary = WorkspaceBoundary::new(&root).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        std::os::unix::fs::symlink(&outside, &root).unwrap();
        assert!(boundary.resolve("child/new.txt", true).is_err());
        std::fs::remove_file(root).unwrap();
        std::fs::remove_dir_all(outside).unwrap();
    }
}
