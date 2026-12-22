fn main() {
    // On Windows, link against softcam.lib produced by the CMake build.
    // CMake outputs to build/Release/ or build/Debug/ depending on config.
    // In CI, we run `cmake --build build --config Release` before `cargo build`,
    // so the lib is at build/Release/softcam.lib.
    #[cfg(target_os = "windows")]
    {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        let lib_path = format!("{}/build/Release", manifest_dir);

        // Tell the linker where to find softcam.lib
        println!("cargo:rustc-link-search=native={}", lib_path);
        println!("cargo:rustc-link-lib=softcam");

        // Copy softcam.dll and the import lib next to the final exe
        // so the runtime can find it. We do this via a post-build step
        // in the CI workflow; here we just make sure linking succeeds.
    }
}