//! Browser-hosted virtual file operations exposed by the session.

use super::types::PureSession;

impl PureSession {
    /// Store bytes at a browser-file path — the wasm/android virtual
    /// filesystem exactly as the facade's import_file contract.
    pub fn import_file(&mut self, path: &str, bytes: &[u8]) {
        let _ = self.try_import_file(path, bytes.to_vec());
    }

    /// Import an owned copy supplied by the host, reporting admission failures.
    pub fn try_import_file(&mut self, path: &str, bytes: Vec<u8>) -> Result<(), String> {
        r_core::vfile::import_browser_file(&mut self.session.heap, path, bytes)
            .map_err(|error| error.to_string())
    }

    /// Read bytes back from a browser-file path.
    pub fn export_file(&self, path: &str) -> Result<Vec<u8>, String> {
        let heap = &self.session.heap;
        let path = if heap.io.browser_files_enabled {
            format!("/{path}")
        } else {
            path.to_owned()
        };
        r_core::vfile::browser_bytes(heap, &path)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| format!("no such browser file: {path}"))
    }

    /// The browser-file paths in insertion-independent sorted order.
    pub fn list_files(&self) -> Vec<String> {
        let mut paths: Vec<String> = self.session.heap.io.browser_files.keys().cloned().collect();
        paths.sort();
        paths
    }

    /// Remove a browser file, answering whether it existed.
    pub fn remove_file(&mut self, path: &str) -> bool {
        let heap = &mut self.session.heap;
        if heap.io.browser_files_enabled {
            r_core::vfile::remove_file(heap, &format!("/{path}")).is_ok()
        } else {
            heap.io.browser_files.remove(path).is_some()
        }
    }
}
