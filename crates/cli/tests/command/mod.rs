//! Where the `star-line` command is that the tests run.

use std::env;
use std::path::PathBuf;

/// The one that was just built, or an older one that `STAR_LINE_COMMAND` names. `scripts/red-first.sh` does that,
/// to see which tests fail with it.
pub fn path() -> PathBuf {
    let older = env::var_os("STAR_LINE_COMMAND").map(PathBuf::from);
    older.unwrap_or_else(|| env!("CARGO_BIN_EXE_star-line").into())
}
