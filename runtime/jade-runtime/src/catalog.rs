//! The apps the shell may start: `<dir>/<name>.cwasm` with `<dir>/<name>.caps`.

use std::path::{Path, PathBuf};

use crate::permission::Permission;
use crate::valid_cwasm::ValidCwasm;

/// The name of an app in the catalog: ASCII letters, digits and `-` only, so it can never name
/// a path (`../x`, `a/b`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct AppName(String);

impl AppName {
    pub fn parse(name: &str) -> Option<Self> {
        let valid =
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        valid.then(|| Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Why an app could not be loaded from the catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogError {
    NotFound,
    Invalid,
}

/// The apps in a directory, fixed when it is created: an app added later is not started.
pub struct AppCatalog {
    dir: PathBuf,
    names: Vec<AppName>,
}

impl AppCatalog {
    pub const DEFAULT_DIR: &str = "/apps";

    /// Lists the `.cwasm` files of `dir` that have a valid name. A missing directory is an empty
    /// catalog.
    pub fn scan(dir: &Path) -> Self {
        let mut names: Vec<AppName> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let is_cwasm = path.extension().is_some_and(|ext| ext == "cwasm");
                let stem = path.file_stem()?.to_str()?.to_owned();
                is_cwasm.then(|| AppName::parse(&stem)).flatten()
            })
            .collect();
        names.sort();
        Self {
            dir: dir.to_owned(),
            names,
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.names.iter().map(|n| n.as_str().to_owned()).collect()
    }

    /// The listed app called `name`. Anything that is not a plain listed name is `NotFound`.
    pub fn find(&self, name: &str) -> Result<&AppName, CatalogError> {
        AppName::parse(name)
            .and_then(|parsed| self.names.iter().find(|listed| **listed == parsed))
            .ok_or(CatalogError::NotFound)
    }

    /// Reads the app's `.cwasm` and its permissions.
    pub fn read(&self, name: &str) -> Result<(ValidCwasm, Permission), CatalogError> {
        let app = self.find(name)?;
        let path = self.dir.join(format!("{}.cwasm", app.as_str()));
        let path = path.to_str().ok_or(CatalogError::Invalid)?;
        let cwasm = ValidCwasm::read(path).map_err(|_| CatalogError::Invalid)?;
        Ok((cwasm, Permission::load(path)))
    }
}
