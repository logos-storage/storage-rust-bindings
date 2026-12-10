use std::fs;
use std::path::{Path, PathBuf};

use super::local;
use super::remote;

pub use super::local::LIBSTORAGE_H;

/// The folders next to libstorage.h: the generated headers that libstorage.h
/// includes, and the TinyCBOR sources that the generated headers need
pub const INCLUDE_DIRS: &[&str] = &["generated", "tinycbor"];

/// Ensures prebuilt binary is available in OUT_DIR
/// Downloads and extracts if not cached
pub fn ensure_prebuilt_binary(
    out_dir: &Path,
    target: &str,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    log_info("Starting ensure_prebuilt_binary");
    log_info(&format!("Target: {}", target));
    log_info(&format!("Output directory: {}", out_dir.display()));

    if let Ok(result) = local::try_local_development_mode(out_dir) {
        return Ok(result);
    }

    remote::download_from_github(out_dir, target)
}

/// Validates that required files exist in the given path
pub fn validate_required_files(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    // Check for at least one .a library file
    let has_library = path
        .read_dir()?
        .filter_map(|e| e.ok())
        .any(|e| e.path().extension().is_some_and(|ext| ext == "a"));

    if !has_library {
        return Err("No library files (.a) found in the directory.".into());
    }

    // Check for required header file
    let libstorage_h = path.join(LIBSTORAGE_H);
    if !libstorage_h.exists() {
        return Err(format!(
            "Required header file not found: {}. \
             Please ensure the folder contains {}",
            libstorage_h.display(),
            LIBSTORAGE_H
        )
        .into());
    }

    for dir in INCLUDE_DIRS {
        let include_dir = path.join(dir);
        if !include_dir.is_dir() {
            return Err(format!(
                "Required folder not found: {}. \
                 Please ensure the folder contains the {} folder of the release archive",
                include_dir.display(),
                dir
            )
            .into());
        }
    }

    Ok(())
}

/// Copies the INCLUDE_DIRS folders from one directory to another.
/// The folders hold only files.
pub fn copy_include_dirs(from: &Path, to: &Path) -> Result<(), Box<dyn std::error::Error>> {
    for dir in INCLUDE_DIRS {
        let dest_dir = to.join(dir);
        fs::create_dir_all(&dest_dir)?;

        for entry in fs::read_dir(from.join(dir))? {
            let path = entry?.path();

            if path.is_file() {
                let file_name = path.file_name().ok_or("Invalid filename")?;
                fs::copy(&path, dest_dir.join(file_name))?;
            }
        }

        log_info(&format!("  Copied folder: {}", dir));
    }

    Ok(())
}

pub fn log_info(message: &str) {
    println!("  [PREBUILT] {}", message);
}
