//! Browser-hosted virtual file operations exposed by the session.

use super::types::PureSession;

impl PureSession {
    /// Store bytes at a browser-file path — the wasm/android virtual
    /// filesystem exactly as the facade's import_file contract.
    pub fn import_file(&mut self, path: &str, bytes: &[u8]) {
        self.session
            .heap
            .io
            .browser_files
            .insert(path.to_string(), bytes.to_vec());
    }

    /// Read bytes back from a browser-file path.
    pub fn export_file(&self, path: &str) -> Result<Vec<u8>, String> {
        self.session
            .heap
            .io
            .browser_files
            .get(path)
            .cloned()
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
        self.session.heap.io.browser_files.remove(path).is_some()
    }
}
