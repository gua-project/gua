//! Version-pinned protocol resources. Only structural validation, no connection
//! to a host. External references cannot fall back to HTTP or the filesystem.
use crate::{Error, Json, Result};
use jsonschema::{Resource, Retrieve, Uri};
use std::{collections::BTreeMap, sync::OnceLock};

fn resources() -> &'static BTreeMap<String, String> {
    static RESOURCES: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    RESOURCES.get_or_init(|| {
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/resources.json")))
            .expect("generated SDK resources")
    })
}
pub fn resource(name: &str) -> Result<&'static str> {
    resources()
        .get(name)
        .map(String::as_str)
        .ok_or(Error::invalid("unknown resource"))
}
pub fn schemas() -> impl Iterator<Item = &'static str> {
    resources()
        .keys()
        .filter(|s| s.ends_with(".schema.json"))
        .map(String::as_str)
}
pub fn schema(name: &str) -> Result<&'static str> {
    if !name.ends_with(".schema.json") {
        return Err(Error::invalid("unknown schema"));
    }
    resource(name)
}

struct Offline;
impl Retrieve for Offline {
    fn retrieve(
        &self,
        _: &Uri<String>,
    ) -> std::result::Result<Json, Box<dyn std::error::Error + Send + Sync>> {
        Err("schema reference not bundled".into())
    }
}

// JSON Schema patterns use ECMAScript escapes. Rust strings can never
// contain lone UTF-16 surrogates (the JSON decoder rejects them), and the
// regex compiler rejects even a negated range of those non-scalar values.
// Express only these two pinned patterns over Unicode scalar values.
fn compiled_input(name: &str) -> Result<Json> {
    let text = schema(name)?
        .replace(r#""^[^\\u0000\\uD800-\\uDFFF]+$""#, r#""^[^\\u0000]+$""#)
        .replace(r#""^[^\\uD800-\\uDFFF]*$""#, r#""^[\\s\\S]*$""#);
    Ok(serde_json::from_str(&text)?)
}
pub fn validate_json(name: &str, document: &str) -> Result<bool> {
    let schema = compiled_input(name)?;
    let document: Json = serde_json::from_str(document)?;
    let mut options = jsonschema::options().with_retriever(Offline);
    for other in schemas().filter(|s| *s != name) {
        let data = compiled_input(other)?;
        let id = data["$id"]
            .as_str()
            .ok_or(Error::invalid("missing schema ID"))?
            .to_owned();
        let resource = Resource::from_contents(data);
        options = options.with_resource(id, resource);
    }
    let validator = options
        .build(&schema)
        .map_err(|e| Error::invalid("schema references").with(e.to_string().into()))?;
    Ok(validator.is_valid(&document))
}
