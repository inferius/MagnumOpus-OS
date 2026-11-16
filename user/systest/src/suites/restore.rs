//! "Obnov po sobe" (`Restore`; dalsi pomucky dle potreby) z `libs/testkit`
//! (sdilene s initem); `remove_paths` nad relaci FS systestu.

pub use testkit::Restore;

use super::{TestResult, devices};

/// Smaze pracovni soubory sady (zaverecny test `uklid`).
pub(super) fn remove_paths(paths: &[&str]) -> TestResult {
    let fs = devices().and_then(|d| d.fs.as_ref()).ok_or("relace FS chybi (testctl::tag::FS)")?;
    testkit::remove_paths(fs, paths)
}
