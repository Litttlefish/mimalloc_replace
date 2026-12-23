use std::env;
use std::path::Path;

fn main() {
    let mut build = cc::Build::new();
    let cargo_manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set");
    let manifest = Path::new(&cargo_manifest_dir).join("mimalloc");
    let crate_src = Path::new(&cargo_manifest_dir).join("shim");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=shim/shim_impl.h");
    build
        // .file(manifest.join("src").join("static.c"))
        .file(crate_src.join("mimalloc_unity.c"))
        .include(manifest.join("include"));

    build
        .define("MI_WIN_INIT_USE_RAW_DLLMAIN", "1")
        .define("MI_TLS_MODEL_WIN32", "1")
        .define("MI_OPT_FREE_SMALL", "1")
        .define("MI_SKIP_COLLECT_ON_EXIT", "1")
        .define("MI_NO_CXX_NEW_HANDLER", "1")
        .define("MI_DEBUG", "0")
        .define("NDEBUG", "1");

    let opt = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default() == "x86_64";

    // if env::var_os("CARGO_FEATURE_DEBUG").is_some() {
    //     build.define("MI_DEBUG", "2").define("MI_SHOW_ERRORS", "1");
    // } else {
    //     build.define("MI_DEBUG", "0").define("NDEBUG", "1");
    // }
    if build.get_compiler().is_like_msvc() || build.get_compiler().is_like_clang_cl() {
        if !cfg!(feature = "compat") {
            build.flag("/arch:AVX2");
            if opt {
                build.define("MI_OPT_SIMD", "1");
            }
        }
        build
            .cpp(true)
            .flag("/Zc:__cplusplus")
            .flag("/O2")
            .flag("/Zc:inline")
            .flag("/Gy")
            .flag("/Ob3")
            .std("c++17");
        println!("cargo:rustc-link-arg=/ENTRY:raw_main");
    } else {
        if !cfg!(feature = "compat") {
            build.flag("-march=x86-64-v3");
            // .flag("-mtune=haswell")
            if opt {
                build.define("MI_OPT_SIMD", "1");
            }
        } else {
            build.flag("-march=x86-64-v2");
        }
        build
            .flag("-Wno-unknown-pragmas")
            .flag("-Wno-date-time")
            .flag("-flto")
            .flag("-ffat-lto-objects")
            .flag("-ffunction-sections")
            .flag("-fdata-sections")
            .flag("-std=c23")
            .flag("-O3")
            // .flag("-fms-extensions")
            .flag("-fomit-frame-pointer")
            .flag("-fvisibility=hidden")
            .flag("-ftls-model=initial-exec")
            .flag("-Wno-static-in-inline")
            .flag_if_supported("-mno-outline");
        println!("cargo:rustc-link-arg=-Wl,--entry=raw_main");
    }
    build.compile("mimalloc");
    // link with libs needed on Windows according to cmakelist
    for lib in ["psapi", "shell32", "user32", "advapi32", "bcrypt"] {
        println!("cargo:rustc-link-lib={lib}");
    }
}
