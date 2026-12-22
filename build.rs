fn main() {
    // On Windows, link against softcam.lib produced by the CMake build.
    // CI runs `cmake --build build --config Release` before `cargo build`,
    // so the import lib is at build/Release/softcam.lib.
    #[cfg(target_os = "windows")]
    {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        let lib_path = format!("{}/build/Release", manifest_dir);
        println!("cargo:rustc-link-search=native={}", lib_path);
        println!("cargo:rustc-link-lib=softcam");
    }
}