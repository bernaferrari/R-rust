use super::{EvalError, Heap};
use r_core::{path_policy::resolve_host_path, vfile};
use std::{
    fs,
    path::{Path, PathBuf},
};

// A sibling alias is a legitimate second path in GNU. Tracking just the
// active chain breaks cycles, while these limits also bound acyclic graphs
// with exponentially many paths. Report errors instead of partial results.
const MAX_DEPTH: usize = 64;
const MAX_VISITS: usize = 1_000_000;
const MAX_LIST_BYTES: usize = 128 * 1024 * 1024;

struct Frame {
    entries: fs::ReadDir,
    identity: PathBuf,
    relative: String,
}

pub(super) struct Listing<'a> {
    heap: &'a Heap,
    visits: usize,
    retained: usize,
    pub(super) paths: Vec<String>,
    full_names: bool,
    recursive: bool,
    all_files: bool,
}

impl<'a> Listing<'a> {
    pub(super) fn new(heap: &'a Heap, full_names: bool, recursive: bool, all_files: bool) -> Self {
        Self {
            heap,
            visits: 0,
            retained: 0,
            paths: Vec::new(),
            full_names,
            recursive,
            all_files,
        }
    }

    fn visit(&mut self) -> Result<(), EvalError> {
        self.heap.check_numerical_limits()?;
        self.visits += 1;
        if self.visits > MAX_VISITS {
            return Err(EvalError::TypeError("directory traversal limit exceeded"));
        }
        Ok(())
    }

    pub(super) fn push(&mut self, root: &str, relative: &str) -> Result<(), EvalError> {
        let extra = if self.full_names { root.len() + 1 } else { 0 };
        self.retained = self.retained.saturating_add(
            relative.len() + extra + size_of::<String>() + size_of::<r_core::intern::InternedStr>(),
        );
        if self.retained > MAX_LIST_BYTES {
            return Err(EvalError::TypeError("directory listing is too large"));
        }
        self.heap.check_allocation(self.retained, 1)?;
        let path = if !self.full_names {
            relative.to_owned()
        } else if relative.is_empty() {
            root.to_owned()
        } else {
            format!("{}/{relative}", root.trim_end_matches('/'))
        };
        self.paths.push(path);
        Ok(())
    }

    pub(super) fn scan(
        &mut self,
        root: &str,
        select: impl Fn(&str, bool) -> bool,
    ) -> Result<bool, EvalError> {
        self.visit()?;
        if self.heap.io.browser_files_enabled {
            if !vfile::browser_dir_exists(self.heap, root) {
                return Ok(false);
            }
            for (relative, dir) in vfile::browser_entries(self.heap, root) {
                self.visit()?;
                if (!self.recursive && relative.contains('/'))
                    || (!self.all_files && relative.split('/').any(|s| s.starts_with('.')))
                {
                    continue;
                }
                if select(relative.rsplit('/').next().unwrap_or(&relative), dir) {
                    self.push(root, &relative)?;
                }
            }
            return Ok(true);
        }
        let mut found = self.host(root, &select)?;
        // Resident package files also exist in native sessions, without
        // exposing a host directory for their virtual prefixes.
        let base = format!("{}/", root.trim_end_matches('/'));
        let heap = self.heap;
        if vfile::installed_directory(heap, root) {
            found = true;
        }
        for (key, directory) in heap
            .io
            .browser_files
            .keys()
            .map(|key| (key.as_str(), false))
            .chain(
                heap.io
                    .browser_directories
                    .iter()
                    .map(|key| (key.as_str(), true)),
            )
        {
            let Some(base) = (if directory {
                base.strip_prefix('/')
            } else {
                Some(base.as_str())
            }) else {
                continue;
            };
            self.visit()?;
            let Some(relative) = key.strip_prefix(base) else {
                continue;
            };
            found = true;
            let mut parts = relative.split('/').peekable();
            let mut path = String::new();
            while let Some(name) = parts.next() {
                if name.is_empty() || (!self.all_files && name.starts_with('.')) {
                    break;
                }
                if !path.is_empty() {
                    path.push('/');
                }
                path.push_str(name);
                if select(name, directory || parts.peek().is_some()) {
                    self.push(root, &path)?;
                }
                if !self.recursive {
                    break;
                }
            }
        }
        Ok(found)
    }

    fn host(
        &mut self,
        root: &str,
        select: &impl Fn(&str, bool) -> bool,
    ) -> Result<bool, EvalError> {
        let heap = self.heap;
        let policy = heap.io.path_policy.as_ref();
        let Some(host) = resolve_host_path(policy, root) else {
            return Ok(false);
        };
        let host = Path::new(&host);
        let Ok(identity) = host.canonicalize() else {
            return Ok(false);
        };
        let Ok(entries) = fs::read_dir(host) else {
            return Ok(false);
        };
        let mut stack = vec![Frame {
            entries,
            identity,
            relative: String::new(),
        }];
        while let Some(parent) = stack.last_mut() {
            self.visit()?;
            let Some(entry) = parent.entries.next() else {
                stack.pop();
                continue;
            };
            let Ok(entry) = entry else {
                continue;
            };
            let filename = entry.file_name();
            let name = filename.to_string_lossy();
            if !self.all_files && name.starts_with('.') {
                continue;
            }
            let relative = if parent.relative.is_empty() {
                name.to_string()
            } else {
                format!("{}/{name}", parent.relative)
            };
            let dir = if policy.is_some() {
                entry
                    .file_type()
                    .is_ok_and(|ft| ft.is_dir() && !ft.is_symlink())
            } else {
                entry
                    .file_type()
                    .is_ok_and(|ft| ft.is_dir() || (ft.is_symlink() && entry.path().is_dir()))
            };
            if select(&name, dir) {
                self.push(root, &relative)?;
            }
            if !self.recursive || !dir {
                continue;
            }
            let path = if policy.is_some() {
                // Gate the logical child again. Never turn a lossy rendering
                // of a host entry into a different directory to traverse.
                if filename.to_str().is_none() {
                    continue;
                }
                let logical = format!("{}/{relative}", root.trim_end_matches('/'));
                let Some(allowed) = resolve_host_path(policy, &logical) else {
                    continue;
                };
                PathBuf::from(allowed)
            } else {
                entry.path()
            };
            let Ok(identity) = path.canonicalize() else {
                continue;
            };
            if stack.iter().any(|frame| frame.identity == identity) {
                continue;
            }
            if stack.len() > MAX_DEPTH {
                return Err(EvalError::TypeError("directory traversal depth exceeded"));
            }
            if let Ok(entries) = fs::read_dir(path) {
                stack.push(Frame {
                    entries,
                    identity,
                    relative,
                });
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn listing_checks_cancellation_between_entries_and_bounds_work() {
        let mut session = crate::session::Session::try_new().expect("initialize session");
        let heap = &mut session.heap;
        let cancel = Arc::new(AtomicBool::new(false));
        heap.limits.cancellation = Some(cancel.clone());
        vfile::enable_browser_files(heap);
        for name in ["/tmp/a", "/tmp/b"] {
            vfile::write_file(heap, name, b"").unwrap();
        }
        let mut listing = Listing::new(heap, false, true, false);
        let err = listing
            .scan("/tmp", |_, _| {
                cancel.store(true, Ordering::Relaxed);
                true
            })
            .unwrap_err();
        assert!(matches!(err, EvalError::TypeError("operation cancelled")));
        cancel.store(false, Ordering::Relaxed);
        listing.visits = MAX_VISITS;
        assert!(listing.visit().is_err());
        listing.retained = MAX_LIST_BYTES;
        assert!(listing.push("/tmp", "more").is_err());
    }
}
