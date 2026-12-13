//! Run once per SDK archive on its target. Consumers do not need Clang.
use std::{env, path::PathBuf};

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../native");
    let mut builder = bindgen::Builder::default()
        .allowlist_function("gua_.*")
        .allowlist_var("GUA_.*")
        .derive_default(true)
        .derive_debug(false)
        .generate_comments(false)
        .layout_tests(true);
    for lib in ["gua-core", "gua-runtime", "gua-testing"] {
        builder = builder.clang_arg(format!("-I{}", root.join(lib).join("include").display()));
    }
    builder
        .header_contents(
            "gua-bindings.h",
            "#include <gua/runtime.h>\n#include <gua/semantic_lint.h>\n#include <gua/testing.h>\n",
        )
        .generate()
        .expect("generating the Gua C ABI requires libclang")
        .write_to_file(env::args_os().nth(1).expect("output path"))
        .expect("cannot write bindings");
}
