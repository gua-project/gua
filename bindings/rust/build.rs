//! Link only the libraries selected by this consumer. Keeping them in OUT_DIR
//! also makes cargo run/test use this SDK's loader path on all four RIDs.
use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=GUA_RUST_SDK");
    let root = env::var_os("GUA_RUST_SDK")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let native = root.join("native");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let target = env::var("TARGET").unwrap();
    let rid = match target.as_str() {
        "x86_64-pc-windows-msvc" => "win-x64",
        "x86_64-unknown-linux-gnu" => "linux-x64",
        "x86_64-apple-darwin" => "osx-x64",
        "aarch64-apple-darwin" => "osx-arm64",
        _ => panic!("unsupported Gua desktop target {target}"),
    };
    let path = native.join("sdk.json");
    println!("cargo:rerun-if-changed={}", path.display());
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(&path).expect(
        "use the matching gua-rust archive or set GUA_RUST_SDK (see bindings/rust/README.md)",
    ))
    .expect("invalid Gua Rust SDK manifest");
    assert_eq!(manifest["schemaVersion"], 1);
    assert_eq!(manifest["rid"], rid, "wrong Gua Rust SDK target");
    assert_eq!(
        manifest["version"],
        env!("CARGO_PKG_VERSION"),
        "wrong Gua Rust SDK version"
    );
    assert_eq!(manifest["abiVersion"], 1);
    let copy = |name: &str| {
        let source = native.join(name);
        println!("cargo:rerun-if-changed={}", source.display());
        let data = fs::read(&source).unwrap_or_else(|e| panic!("cannot read {source:?}: {e}"));
        assert_eq!(
            manifest["files"][name],
            format!("{:x}", Sha256::digest(&data)),
            "wrong SDK file: {name}"
        );
        fs::write(out.join(name), data).unwrap();
    };
    copy("bindings.rs");
    if env::var_os("CARGO_FEATURE_TESTING").is_some() {
        copy("viewer.js");
    }
    if env::var_os("CARGO_FEATURE_SCHEMAS").is_some() {
        let resources = manifest["resources"]
            .as_object()
            .expect("missing SDK resources");
        let mut values = std::collections::BTreeMap::new();
        for (name, hash) in resources {
            let file = name.strip_prefix("schemas/").unwrap_or(name);
            assert!(
                file.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
                    && !file.starts_with('.')
            );
            let path = root.join(name);
            println!("cargo:rerun-if-changed={}", path.display());
            let bytes = fs::read(&path).expect("missing SDK file");
            assert_eq!(
                hash,
                &format!("{:x}", Sha256::digest(&bytes)),
                "wrong SDK file: {name}"
            );
            assert!(
                values
                    .insert(file, String::from_utf8(bytes).unwrap())
                    .is_none()
            );
        }
        fs::write(
            out.join("resources.json"),
            serde_json::to_vec(&values).unwrap(),
        )
        .unwrap();
    }
    fs::write(out.join("identity.json"), manifest["build"].to_string()).unwrap();
    println!("cargo:rustc-link-search=native={}", out.display());
    for name in ["gua", "gua_runtime", "gua_testing"] {
        if name == "gua_testing" && env::var_os("CARGO_FEATURE_TESTING").is_none() {
            continue;
        }
        match rid {
            "win-x64" => {
                copy(&format!("{name}.lib"));
                copy(&format!("{name}.dll"));
            }
            "linux-x64" => copy(&format!("lib{name}.so")),
            _ => copy(&format!("lib{name}.dylib")),
        }
        println!("cargo:rustc-link-lib=dylib={name}");
    }
}
