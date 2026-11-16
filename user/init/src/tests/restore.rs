//! "Obnov po sobe" (`Restore`, `Reap`, `remove_tree`): sdilene se
//! systestem v `libs/testkit`. Tady jen `remove_paths` nad korenovou
//! relaci FS initu.

pub use testkit::{Reap, Restore, remove_tree};

use super::{TestResult, devices};

/// Smaze pracovni soubory sady (zaverecny test `uklid`); chybejici cesta
/// nevadi (sada neprobehla cela nebo uklidila sama).
pub(super) fn remove_paths(paths: &[&str]) -> TestResult {
    let fs = devices().and_then(|d| d.fs.as_ref()).ok_or("sluzba fsd nebezi")?;
    testkit::remove_paths(fs, paths)
}
