// SPDX-License-Identifier: GPL-3.0-only
//! Bundles the CSS and icons, and builds whisper.cpp (speech to text) into the binary for
//! 64-bit ARM phones, like the Android app's CMakeLists.txt: CPU only, ARMv8.2-A with
//! half-precision maths and dot product, no OpenMP, nothing downloaded.

fn main() {
    // musl gives a thread 128 KB of stack unless the program or a library asks for more. The app gets
    // 2 MB through GTK (pixman), but the test program doesn't load GTK, and GStreamer's file writer
    // alone puts 120 KB on the stack: recording Opus in a test crashed. 1 MB, only used when needed.
    println!("cargo:rustc-link-arg=-Wl,-z,stack-size=1048576");
    glib_build_tools::compile_resources(&["data"], "data/resources.gresource.xml", "recorderctrl.gresource");
    println!("cargo:rerun-if-changed=native/whisper_shim.cpp");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(whisper)");
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if arch != "aarch64" {
        // Other computers (building on a PC for quick checks): speech to text isn't built in.
        return;
    }
    println!("cargo:rustc-cfg=whisper");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out.join("ggml-version.h"), "#pragma once\n#define GGML_VERSION \"0.26.0\"\n#define GGML_COMMIT \"d1be6fde\"\n").unwrap();
    let w = "whisper.cpp";
    let g = "whisper.cpp/ggml/src";
    let defs: &[(&str, Option<&str>)] = &[
        ("NDEBUG", None),
        ("_GNU_SOURCE", None),
        ("GGML_USE_CPU", None),
        ("GGML_USE_LLAMAFILE", None),
        ("GGML_USE_DOTPROD", None),
        ("GGML_USE_FP16_VECTOR_ARITHMETIC", None),
        ("GGML_SCHED_MAX_COPIES", Some("4")),
        ("WHISPER_VERSION", Some("\"1.9.5\"")),
    ];
    let includes = [format!("{w}/include"), format!("{w}/src"), format!("{w}/ggml/include"), g.to_string(), format!("{g}/ggml-cpu"), out.display().to_string()];
    let flags = ["-O3", "-march=armv8.2-a+fp16+dotprod", "-ffunction-sections", "-fdata-sections", "-fvisibility=hidden", "-w"];
    let c_files = ["ggml.c", "ggml-alloc.c", "ggml-quants.c", "ggml-cpu/ggml-cpu.c", "ggml-cpu/quants.c", "ggml-cpu/arch/arm/quants.c"];
    let cpp_files = [
        "ggml.cpp", "ggml-backend.cpp", "ggml-backend-meta.cpp", "ggml-backend-reg.cpp", "ggml-opt.cpp", "ggml-threading.cpp", "gguf.cpp",
        "ggml-cpu/ggml-cpu.cpp", "ggml-cpu/repack.cpp", "ggml-cpu/hbm.cpp", "ggml-cpu/traits.cpp", "ggml-cpu/binary-ops.cpp",
        "ggml-cpu/unary-ops.cpp", "ggml-cpu/vec.cpp", "ggml-cpu/ops.cpp", "ggml-cpu/llamafile/sgemm.cpp",
        "ggml-cpu/arch/arm/repack.cpp", "ggml-cpu/arch/arm/cpu-feats.cpp", "ggml-cpu/tiled/tiled.cpp", "ggml-cpu/tiled/tiled-kernel.cpp",
        "ggml-cpu/amx/amx.cpp", "ggml-cpu/amx/mmq.cpp",
    ];
    let mut c = cc::Build::new();
    c.std("c11");
    for (k, v) in defs {
        c.define(k, *v);
    }
    for i in &includes {
        c.include(i);
    }
    for f in flags {
        c.flag(f);
    }
    for f in c_files {
        c.file(format!("{g}/{f}"));
    }
    c.compile("ggml_c");
    let mut cpp = cc::Build::new();
    cpp.cpp(true).std("c++17");
    for (k, v) in defs {
        cpp.define(k, *v);
    }
    for i in &includes {
        cpp.include(i);
    }
    for f in flags {
        cpp.flag(f);
    }
    for f in cpp_files {
        cpp.file(format!("{g}/{f}"));
    }
    cpp.file(format!("{w}/src/whisper.cpp"));
    cpp.file(format!("{w}/src/aneforge/whisper-aneforge.cpp"));
    cpp.file("native/whisper_shim.cpp");
    cpp.cpp_link_stdlib("stdc++");
    cpp.compile("whisper");
    println!("cargo:rustc-link-lib=m");
}
