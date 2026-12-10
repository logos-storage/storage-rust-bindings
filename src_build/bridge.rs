use std::path::Path;

pub const BRIDGE_SOURCE: &str = "src/ffi/bridge.c";
pub const BRIDGE_HEADER: &str = "src/ffi/bridge.h";

/// The TinyCBOR sources that the release archive ships in its tinycbor folder
const TINYCBOR_SOURCES: &[&str] = &[
    "cborencoder.c",
    "cborencoder_close_container_checked.c",
    "cborparser.c",
    "cborparser_dup_string.c",
    "cborerrorstrings.c",
];

/// Compiles the C bridge and the TinyCBOR sources.
/// The storage_ctx_* functions of libstorage are static inline, so Rust calls
/// them through the bridge. They encode the requests with TinyCBOR.
/// The bridge is compiled first: it uses TinyCBOR, so it comes before it at link time.
pub fn compile_bridge(lib_dir: &Path) {
    println!("  [BRIDGE] Starting compile_bridge");
    println!("  [BRIDGE] Include directory: {}", lib_dir.display());

    // The generated header defines static functions that the bridge doesn't use
    cc::Build::new()
        .include(lib_dir)
        .file(BRIDGE_SOURCE)
        .flag_if_supported("-Wno-unused-function")
        .compile("storage_bridge");
    println!("  [BRIDGE] ✓ Bridge compiled");

    let tinycbor_dir = lib_dir.join("tinycbor");
    let mut tinycbor = cc::Build::new();
    tinycbor.include(lib_dir).warnings(false);
    for source in TINYCBOR_SOURCES {
        tinycbor.file(tinycbor_dir.join(source));
    }
    tinycbor.compile("tinycbor");
    println!("  [BRIDGE] ✓ TinyCBOR compiled");

    println!("cargo:rerun-if-changed={}", BRIDGE_SOURCE);
    println!("cargo:rerun-if-changed={}", BRIDGE_HEADER);
    println!("  [BRIDGE] ✓ compile_bridge completed successfully");
}
