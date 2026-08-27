fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let omap = root.join("omap");
    let srcs = [
        "common/encutils.cpp",
        "common/tracing/tracer.cpp",
        "external_memory/server/serverBackend.cpp",
    ];
    let mut b = cc::Build::new();
    b.cpp(true)
        .std("c++20")
        .include(&omap)
        .flag("-O3")
        .flag("-fopenmp")
        .flag("-maes")
        .flag("-mpclmul")
        .flag("-msse4.1")
        .flag("-mavx2")
        .flag("-Wno-unused-parameter")
        .flag("-Wno-sign-compare");
    for s in srcs {
        b.file(omap.join(s));
    }
    b.file(root.join("rust/shim.cpp"));
    b.compile("omap_c");
    println!("cargo:rustc-link-lib=gomp");
    println!("cargo:rustc-link-lib=crypto");
    println!("cargo:rerun-if-changed=shim.cpp");
}
