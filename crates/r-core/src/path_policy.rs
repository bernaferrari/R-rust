//! Session filesystem policy. Resolution is lexical. Host operations also
//! reject symlinks below trusted roots. Hosts must keep those directories
//! private to prevent concurrent replacement between checks and I/O.

/// Absolute paths require a matching grant. Relative paths resolve under
/// the virtual root, or fail when the host has not provided one.
#[derive(Debug, Clone, Default)]
pub struct PathPolicy {
    pub allowed_roots: Vec<String>,
    pub virtual_root: String,
    // Never promote a directory selected by R to a trusted root.
    working_directory: Option<String>,
    /// Optional bundled package tree. It can be read, never replaced.
    pub read_only_root: Option<String>,
}

impl PathPolicy {
    pub fn new(allowed_roots: Vec<String>, virtual_root: impl Into<String>) -> PathPolicy {
        PathPolicy {
            allowed_roots,
            virtual_root: virtual_root.into(),
            working_directory: None,
            read_only_root: None,
        }
    }

    pub fn working_directory(&self) -> &str {
        self.working_directory
            .as_deref()
            .unwrap_or(&self.virtual_root)
    }

    /// Change only this session's relative path base. Other absolute grants
    /// (such as the app cache) must not extend the relative path boundary.
    pub fn set_working_directory(&mut self, path: &str) -> std::io::Result<String> {
        let root = std::path::Path::new(&self.virtual_root);
        if path.is_empty() || !root.is_absolute() {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        let resolved = gate_host_path(Some(self), path)?;
        let next = std::path::Path::new(&resolved);
        if !next.starts_with(root) || !next.is_dir() {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        Ok(self
            .working_directory
            .replace(resolved)
            .unwrap_or_else(|| self.virtual_root.clone()))
    }

    /// Normalize one path lexically: `.` segments drop, `..` pops the
    /// trailing segment, root-anchored paths keep their anchor. Never
    /// allocates host knowledge — purely the string's own structure.
    fn normalize(path: &str) -> (bool, Vec<String>) {
        let absolute = path.starts_with('/');
        let mut segments: Vec<String> = Vec::new();
        for segment in path.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    segments.pop();
                }
                other => segments.push(other.to_string()),
            }
        }
        (absolute, segments)
    }

    /// Whether one normalized path escapes upward past its own root —
    /// `../../etc` carries more `..` than segments at some prefix.
    fn escapes(path: &str) -> bool {
        let mut depth: i64 = 0;
        for segment in path.split('/') {
            match segment {
                "" | "." => {}
                ".." => depth -= 1,
                _ => depth += 1,
            }
            if depth < 0 {
                return true;
            }
        }
        false
    }

    /// Gate one candidate path: the host location the operation may use,
    /// or the refusal reason. Absolute paths pass only inside an allowed
    /// root; relative paths and escapes resolve inside the virtual root.
    pub fn resolve(&self, path: &str) -> Result<String, String> {
        #[cfg(windows)]
        let normalized_input = path.replace('\\', "/");
        #[cfg(windows)]
        let path = normalized_input.as_str();
        #[cfg(windows)]
        if path.contains(':') {
            let candidate = std::path::Path::new(path);
            if candidate.is_absolute()
                && !candidate
                    .components()
                    .any(|c| c == std::path::Component::ParentDir)
                && self
                    .allowed_roots
                    .iter()
                    .any(|root| candidate.starts_with(root))
            {
                return Ok(path.to_owned());
            }
            return Err("path outside the session's permitted roots".into());
        }
        if path.starts_with('/') {
            let normalized = PathPolicy::normalize(path).1.join("/");
            let full = format!("/{normalized}");
            for root in &self.allowed_roots {
                let root_norm = {
                    let (_, root_segments) = PathPolicy::normalize(root);
                    format!("/{}", root_segments.join("/"))
                };
                if full == root_norm || full.starts_with(&format!("{root_norm}/")) {
                    return Ok(full);
                }
            }
            return Err(format!(
                "absolute path '{path}' is outside the session's permitted roots"
            ));
        }
        if self.virtual_root.is_empty() {
            return Err("no host working directory has been configured".to_string());
        }
        let combined;
        let path = if let Some(cwd) = &self.working_directory {
            let offset = std::path::Path::new(cwd)
                .strip_prefix(&self.virtual_root)
                .map_err(|_| "working directory outside the virtual root")?;
            combined = format!("{}/{path}", offset.display());
            &combined
        } else {
            path
        };
        if PathPolicy::escapes(path) {
            return Err(format!("path '{path}' escapes the session's virtual root"));
        }
        let normalized = PathPolicy::normalize(path).1.join("/");
        let root = self.virtual_root.trim_end_matches('/');
        if normalized.is_empty() {
            Ok(root.to_string())
        } else {
            Ok(format!("{root}/{normalized}"))
        }
    }
}

/// The enforcement primitive for iterator-shaped file operations: the
/// resolved host path, or None when the policy refuses exactly as the
/// operation's own failure channel needs — denied removals report false,
/// denied reads error, denied writes fail, each in GNU's shape.
pub fn resolve_host_path(policy: Option<&PathPolicy>, path: &str) -> Option<String> {
    gate_host_path(policy, path).ok()
}

/// The heap-facing gate: permissive when no policy is configured exactly
/// as the native default, enforcing otherwise. Returns the path the host
/// operation may use.
pub fn gate_host_path(policy: Option<&PathPolicy>, path: &str) -> std::io::Result<String> {
    let Some(policy) = policy else {
        return Ok(path.to_owned());
    };
    let host = policy
        .resolve(path)
        .map_err(|reason| std::io::Error::new(std::io::ErrorKind::PermissionDenied, reason))?;
    // App roots are supplied by the host. A link beneath a root must
    // not redirect a file operation outside that grant.
    let candidate = std::path::Path::new(&host);
    for part in candidate.ancestors() {
        if part == std::path::Path::new(&policy.virtual_root)
            || policy
                .allowed_roots
                .iter()
                .any(|root| part == std::path::Path::new(root))
        {
            break;
        }
        if part.is_symlink() {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(host)
}

pub fn gate_host_write_path(policy: Option<&PathPolicy>, path: &str) -> std::io::Result<String> {
    let host = gate_host_path(policy, path)?;
    if let Some(root) = policy.and_then(|p| p.read_only_root.as_ref()) {
        let candidate = std::path::Path::new(&host);
        let root = std::path::Path::new(root);
        if candidate.starts_with(root) || root.starts_with(candidate) {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(host)
}

pub fn resolve_host_write_path(policy: Option<&PathPolicy>, path: &str) -> Option<String> {
    gate_host_write_path(policy, path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> PathPolicy {
        PathPolicy::new(vec!["/system/lib".to_string()], "tmp")
    }

    #[test]
    fn relative_paths_resolve_inside_virtual_root() {
        assert_eq!(policy().resolve("data/x.csv").unwrap(), "tmp/data/x.csv");
        assert_eq!(policy().resolve("x.csv").unwrap(), "tmp/x.csv");
    }

    #[test]
    fn dot_segments_normalize_lexically() {
        assert_eq!(policy().resolve("./a/../b").unwrap(), "tmp/b");
        assert_eq!(policy().resolve("a/./b/./c").unwrap(), "tmp/a/b/c");
    }

    #[test]
    fn escapes_are_refused() {
        assert!(policy().resolve("../outside").is_err());
        assert!(policy().resolve("a/../../outside").is_err());
        // An escape attempt that never leaves depth-negative ground stays.
        assert_eq!(policy().resolve("a/../b").unwrap(), "tmp/b");
    }

    #[test]
    fn absolute_paths_pass_only_inside_allowed_roots() {
        assert_eq!(
            policy().resolve("/system/lib/stats/parts").unwrap(),
            "/system/lib/stats/parts"
        );
        assert!(policy().resolve("/etc/passwd").is_err());
        assert!(policy().resolve("/system/libevil/x").is_err());
    }

    #[test]
    fn empty_policy_denies_both_relative_and_absolute_host_access() {
        let policy = PathPolicy::default();
        for path in ["", ".", "file", "sub/file", "../file", "/file"] {
            assert!(policy.resolve(path).is_err(), "{path}");
        }
    }

    #[test]
    fn no_policy_is_permissive() {
        assert_eq!(
            gate_host_path(None, "/anywhere/at/all").unwrap(),
            "/anywhere/at/all"
        );
    }

    #[test]
    fn gated_violations_are_permission_denied() {
        let policy = policy();
        let failure = gate_host_path(Some(&policy), "/etc/passwd").unwrap_err();
        assert_eq!(failure.kind(), std::io::ErrorKind::PermissionDenied);
    }
}
