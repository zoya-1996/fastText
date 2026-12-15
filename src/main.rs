// Started from the desktop, the app has no use for a console window.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::path::PathBuf;

fn main() {
    // Files and folders named on the command line open at launch. Flags are
    // not paths: macOS passes `-psn_…` to apps started from Finder.
    let paths = std::env::args_os()
        .skip(1)
        .filter(|arg| !arg.to_string_lossy().starts_with('-'))
        .map(PathBuf::from)
        .collect();
    fasttext::run(paths);
}
