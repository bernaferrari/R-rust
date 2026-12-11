//! Package discovery, metadata, and loading through the host library paths.

use super::super::values::RValue;
use super::types::PureSession;

impl PureSession {
    /// The package's install directory when it exists under any library
    /// path — GNU's find.package scan order exactly: first hit wins.
    fn find_package_dir(&self, package: &str) -> Option<std::path::PathBuf> {
        let io = &self.session.heap.io;
        if io.browser_files_enabled {
            return None;
        }
        for library in self.runtime_paths.library_paths() {
            let dir = std::path::PathBuf::from(library).join(package);
            let description = dir.join("DESCRIPTION");
            if let Some(host) = r_core::path_policy::resolve_host_path(
                io.path_policy.as_ref(),
                description.to_str()?,
            ) && std::path::Path::new(&host).is_file()
            {
                return Some(dir);
            }
        }
        None
    }

    pub fn package_available(&self, package: &str) -> bool {
        // Loadable is the truthful answer: on disk under the library
        // paths or baked into the runtime — library() succeeds for both.
        valid_package_name(package)
            && (self.find_package_dir(package).is_some() || baked_package_info(package).is_some())
    }

    pub fn package_path(&self, package: &str) -> Option<String> {
        if !valid_package_name(package) {
            return None;
        }
        self.find_package_dir(package)
            .map(|path| path.to_string_lossy().into_owned())
    }

    /// Loads the package through the R-level library path exactly as the
    /// facade does — the primitive scans, builds and attaches namespaces.
    pub fn load_package(&mut self, package: &str) -> Result<(), String> {
        if !valid_package_name(package) {
            return Err("invalid package name".to_string());
        }
        let result = self.eval(&format!("library(\"{package}\")"));
        match result.typed {
            RValue::Error(message) => Err(message),
            _ => Ok(()),
        }
    }

    pub fn package_info(&self, package: &str) -> Option<super::packages::RPackageInfo> {
        if valid_package_name(package)
            && let Some(dir) = self.find_package_dir(package)
            && let Some(info) = super::packages::package_info_from_path(
                package,
                &dir,
                &self.runtime_paths.library_paths(),
            )
        {
            return Some(info);
        }
        baked_package_info(package)
    }

    /// Every baked package exactly as the facade's installed-package
    /// enumeration — the pure world carries the base set pinned.
    pub fn installed_packages(&self) -> Vec<super::packages::RPackageInfo> {
        super::packages::installed_packages_from_library_paths(&self.runtime_paths.library_paths())
    }
}

// The baked package set exactly as the pinned assets carry it — the
// base-package inventory GNU R installs, minus the internal compiler
// assets that never surface as a user package.

// Read one field of a Debian-control-format DESCRIPTION exactly as the
/// facade's filesystem parser does — continuation lines join with spaces.
fn description_field(description: &str, field: &str) -> String {
    let prefix = format!("{field}:");
    let mut value = String::new();
    let mut in_field = false;
    for line in description.lines() {
        if let Some(rest) = line.strip_prefix(&prefix) {
            value = rest.trim().to_string();
            in_field = true;
        } else if in_field && line.starts_with(' ') {
            value.push(' ');
            value.push_str(line.trim());
        } else if in_field {
            break;
        }
    }
    value
}

fn valid_package_name(package: &str) -> bool {
    let mut chars = package.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && package
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '.')
}

fn baked_package_info(package: &str) -> Option<super::packages::RPackageInfo> {
    let (name, description) = r_base::assets::BAKED_PACKAGES
        .iter()
        .find(|(n, _)| *n == package)?;
    Some(super::packages::RPackageInfo {
        name: name.to_string(),
        version: description_field(description, "Version"),
        title: description_field(description, "Title"),
        description: description_field(description, "Description"),
        license: description_field(description, "License"),
        depends: description_field(description, "Depends"),
        imports: description_field(description, "Imports"),
        suggests: description_field(description, "Suggests"),
        needs_compilation: description_field(description, "NeedsCompilation") == "yes",
        path: format!("<baked:{name}>"),
        library_path: "<baked>".to_string(),
    })
}
