#![cfg(feature = "schemas")]
use gua_sdk::{Result, distribution::*};

#[test]
fn packaged_schema_closure_and_resources() -> Result<()> {
    for name in [
        "LICENSE",
        "Viewer.LICENSES.txt",
        "viewer-version.json",
        "trace-observe-semantics.mjs",
    ] {
        assert!(!resource(name)?.is_empty());
        assert!(schema(name).is_err());
    }
    assert!(schema("../ui-tree.schema.json").is_err());
    assert!(schemas().count() >= 37);
    for name in schemas() {
        if let Err(e) = validate_json(name, "null") {
            panic!("{name} {}", e.details);
        }
    }
    assert!(validate_json(
        "testing-command-v1.schema.json",
        r#"{"op":"query","selector":{"role":{"value":"button"}}}"#
    )?);
    assert!(!validate_json(
        "testing-command-v1.schema.json",
        r#"{"op":"query","selector":{"role":"button"}}"#
    )?);
    assert!(validate_json(
        "timed-segment-v1.schema.json",
        include_str!("../../../protocol/fixtures/timed-testing-v1.json")
    )?);
    Ok(())
}
