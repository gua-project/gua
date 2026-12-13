use super::*;
use crate::Profile;
mod lifecycle;
pub use lifecycle::TraceLifecycle;
mod observations;
pub use observations::TraceObservations;
#[cfg(feature = "schemas")]
mod capture;
#[cfg(feature = "schemas")]
pub use capture::TreeCapture;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{BufRead, BufReader, Read},
    path::Path,
    rc::{Rc, Weak},
};

struct Writer(NonNull<gua_testing_trace_t>);
impl Writer {
    fn write(&self, command: Json) -> Result<Report> {
        let event = cstr(&command.to_string())?;
        // Rc is confined to the caller's thread. The native writer makes
        // no callbacks, so these synchronous writes cannot overlap.
        Report::take("trace write", unsafe {
            gua_testing_trace_write_v1(self.0.as_ptr(), event.as_ptr())
        })
    }
    fn check_open(&self) -> Result<()> {
        if self.write(json!({"op":"status"}))?.details["finalized"] != false {
            return Err(Error::invalid("trace closed"));
        }
        Ok(())
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        unsafe { gua_testing_trace_destroy(self.0.as_ptr()) }
    }
}

/// Trace v1 writer. Complete explicitly to inspect storage separately from
/// the fixed primary outcome. Dropping an open trace interrupts it.
pub struct Trace {
    writer: Rc<Writer>,
    id: String,
    profile: Profile,
    #[cfg(feature = "schemas")]
    secrets: Json,
}
impl Trace {
    pub fn new(parent: &Path, options: &Json) -> Result<Self> {
        check_build()?;
        // Windows canonicalization gives the native writer an extended-length
        // path for existing output roots, including deeply nested CI temp dirs.
        #[cfg(windows)]
        let parent = parent.canonicalize().unwrap_or_else(|_| parent.to_owned());
        let parent = cstr(
            parent
                .to_str()
                .ok_or(Error::invalid("trace directory UTF-8"))?,
        )?;
        let arguments = cstr(&options.to_string())?;
        let mut raw = ptr::null_mut();
        let result =
            unsafe { gua_testing_trace_create_v1(parent.as_ptr(), arguments.as_ptr(), &mut raw) };
        let writer = NonNull::new(raw).map(Writer);
        let report = Report::take("trace create", result)?;
        Ok(Self {
            writer: Rc::new(writer.ok_or(Error::new("trace", status::INTERNAL))?),
            id: report.text()?.to_owned(),
            profile: if options["profile"] == "player" {
                Profile::Player
            } else {
                Profile::Debug
            },
            #[cfg(feature = "schemas")]
            secrets: options.get("secrets").cloned().unwrap_or_else(|| json!([])),
        })
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    /// Also supports observe, phase, primary, record, correlate and status.
    pub fn write(&mut self, command: Json) -> Result<Report> {
        self.writer.write(command)
    }
    pub fn begin(&mut self, kind: &str, label: &str) -> Result<String> {
        Ok(self
            .write(json!({"op":"begin","kind":kind,"label":label}))?
            .text()?
            .to_owned())
    }
    pub fn end(&mut self, step: &str, outcome: &str) -> Result<()> {
        self.write(json!({"op":"end","stepId":step,"outcome":outcome}))
            .map(drop)
    }
    pub fn record(&mut self, step: &str, kind: &str, data: &Json, sensitive: bool) -> Result<()> {
        self.write(
            json!({"op":"record","stepId":step,"type":kind,"data":data,"sensitive":sensitive}),
        )
        .map(drop)
    }
    // Preserve the original capture error even if the bounded writer can
    // only retain a quality issue. Never forward an arbitrary error string.
    fn capture_failure(&mut self, step: &str, channel: &str, reason: &str) {
        let _ = self
            .write(json!({"op":"captureFailure","stepId":step,"channel":channel,"reason":reason}));
    }
    /// Record an already received spatial result. Never re-run the queries.
    /// Only the host's completion states determine the outcome of this step.
    pub fn spatial_batch(
        &mut self,
        step: &str,
        batch: &crate::Document,
        advertisement: Option<&crate::Document>,
    ) -> Result<()> {
        use crate::{Document, DocumentType};
        if self.profile != Profile::Debug {
            return Err(Error::new("spatial trace profile", status::REJECTED));
        }
        let checked = |d: &Document, ty| Document::parse(ty, &d.json()?.to_string())?.json();
        let result = checked(batch, DocumentType::BatchResult)?;
        let descriptor = advertisement
            .map(|d| checked(d, DocumentType::Advertisement))
            .transpose()?;
        let items = result["items"]
            .as_array()
            .filter(|a| !a.is_empty())
            .ok_or(Error::invalid("empty spatial result"))?;
        let passed = items.iter().all(|i| i["state"] == "completed");
        let states:Vec<_>=items.iter().map(|i|json!({"requestId":i["requestId"],"queryId":i["queryId"],"state":i["state"],"reason":i["reason"]})).collect();
        self.record(step,"spatial.received",&json!({"batchId":result["batchId"],"live":true,"savedRequery":false,"storageStatus":"unconfirmed",
            "queryTruncated":items.iter().any(|i|i["result"]["truncated"]==true),"states":states}),false)?;
        self.attach(step,"gua.spatial.batch.r1",&json!({"result":result,"advertisement":descriptor,"evidence":"received-live-result","savedRequery":false}),false)?;
        self.record(
            step,
            "spatial.storage",
            &json!({"stored":true,"storageOmitted":false}),
            false,
        )?;
        self.end(step, if passed { "passed" } else { "failed" })
    }
    pub fn profile(&self) -> Profile {
        self.profile
    }
    pub fn action(&mut self, step: &str, source: &str, result: &Result<Report>) -> Result<()> {
        let (status, details) = match result {
            Ok(r) => (0, r.details()),
            Err(e) => (e.code, &e.details),
        };
        self.write(
            json!({"op":"action","stepId":step,"sourceId":source,"status":status,"result":details}),
        )
        .map(drop)
    }
    /// Low-level attachment of caller-authorized content. For typed
    /// Recording, diagnostics and profile checks prefer capture/recording.
    pub fn attach(
        &mut self,
        step: &str,
        schema: &str,
        content: &Json,
        sensitive: bool,
    ) -> Result<()> {
        let result = self.write(json!({"op":"attach","stepId":step,"schema":schema,"content":content,"sensitive":sensitive})).map(drop);
        if result.is_err() {
            let (channel, reason) = match schema {
                "gua.spatial.batch.r1" => ("gua.spatial.batch.r1", "spatial-storage-omitted"),
                "gua.trace.screenshot.v1" => ("screenshot", "screenshot-unavailable"),
                _ => ("attachment", "attachment-unavailable"),
            };
            self.capture_failure(step, channel, reason);
        }
        result
    }
    pub fn flush(&mut self) -> Result<Json> {
        Ok(self.write(json!({"op":"flush"}))?.into_json())
    }
    pub fn complete(&mut self, outcome: &str) -> Result<Json> {
        Ok(self
            .write(json!({"op":"complete","outcome":outcome}))?
            .into_json())
    }
    pub fn status(&mut self) -> Result<Json> {
        Ok(self.write(json!({"op":"status"}))?.into_json())
    }
}

#[derive(Debug)]
pub struct TraceData {
    pub manifest: Json,
    pub events: Vec<Json>,
    pub blobs: BTreeMap<String, Json>,
    pub issues: Vec<String>,
}

const RECORD_LIMIT: u64 = 4 * 1024 * 1024;
const SEQUENCE_LIMIT: u64 = (1 << 53) - 1;
fn hex(text: &str, n: usize) -> bool {
    text.len() == n
        && text
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
fn file(path: &Path) -> Result<fs::File> {
    // Only local, known paths under the caller's private artifact directory.
    for part in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        let metadata = part.symlink_metadata()?;
        if metadata.is_symlink() {
            return Err(Error::invalid("trace link"));
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err(Error::invalid("trace reparse point"));
            }
        }
    }
    if !path.is_file() {
        return Err(Error::invalid("trace file"));
    }
    Ok(fs::File::open(path)?)
}
fn bounded(path: &Path, limit: u64, budget: &mut u64) -> Result<Vec<u8>> {
    let limit = limit.min(*budget);
    let mut buf = Vec::new();
    file(path)?.take(limit + 1).read_to_end(&mut buf)?;
    *budget = budget.saturating_sub(buf.len() as u64);
    if buf.len() as u64 > limit {
        return Err(Error::invalid("reader-limit"));
    }
    Ok(buf)
}
fn manifest_ok(m: &Json) -> bool {
    let q = &m["quality"];
    m["schemaVersion"] == 1
        && m["traceId"].as_str().is_some_and(|s| hex(s, 32))
        && matches!(m["captureMode"].as_str(), Some("recent" | "streaming"))
        && matches!(m["savePolicy"].as_str(), Some("always" | "onFailure"))
        && matches!(m["profile"].as_str(), Some("player" | "debug"))
        && matches!(
            m["primaryOutcome"].as_str(),
            Some("passed" | "failed" | "unknown" | "interrupted")
        )
        && m["finalized"].is_boolean()
        && m["collectionClock"].is_string()
        && m["startedAt"].is_string()
        && m["lastSequence"]
            .as_u64()
            .is_some_and(|v| v <= SEQUENCE_LIMIT)
        && q["detailStopped"].is_boolean()
        && q["evictedSteps"].is_u64()
        && q["droppedEvents"].is_u64()
        && q["issues"]
            .as_array()
            .is_some_and(|a| a.len() <= 64 && a.iter().all(Json::is_string))
}
fn blob(root: &Path, relative: &str, budget: &mut u64) -> Result<Json> {
    let (dir, name) = relative
        .split_once('/')
        .ok_or(Error::invalid("invalid-blob-reference"))?;
    let digest = name
        .strip_suffix(".json")
        .ok_or(Error::invalid("invalid-blob-reference"))?;
    if !matches!(dir, "attachments" | "snapshots") || !hex(digest, 64) {
        return Err(Error::invalid("invalid-blob-reference"));
    }
    let data = bounded(&root.join(relative), RECORD_LIMIT, budget)?;
    if format!("{:x}", Sha256::digest(&data)) != digest {
        return Err(Error::invalid("blob-hash-mismatch"));
    }
    Ok(serde_json::from_slice(&data)?)
}

impl TraceData {
    /// Render the same self-contained offline viewer as Inspector. The
    /// snapshot must already be authorized and redacted. The byte limit
    /// includes the viewer, JSON and document markup.
    pub fn render_html(&self, limit: usize) -> Result<Vec<u8>> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        use std::io::Write;
        let script = include_str!(concat!(env!("OUT_DIR"), "/viewer.js"));
        if script.to_ascii_lowercase().contains("</script") {
            return Err(Error::invalid("viewer bundle"));
        }
        let hash = STANDARD.encode(Sha256::digest(script.as_bytes()));
        let prefix = format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'sha256-{hash}'; style-src 'unsafe-inline'; connect-src 'none'; img-src data:; base-uri 'none'; form-action 'none'"><title>Gua Trace Viewer v1</title></head><body><div id="root"></div><script type="application/json" id="gua-trace-data">"#
        );
        let suffix = format!("</script><script>{script}</script></body></html>");
        let mut output = HtmlBuffer {
            bytes: prefix.into_bytes(),
            limit: limit.saturating_sub(suffix.len()),
        };
        output.write_all(br#"{"manifest":"#)?;
        serde_json::to_writer(&mut output, &self.manifest)?;
        output.write_all(br#","events":"#)?;
        serde_json::to_writer(&mut output, &self.events)?;
        output.write_all(br#","blobs":"#)?;
        serde_json::to_writer(&mut output, &self.blobs)?;
        output.write_all(br#","issues":"#)?;
        serde_json::to_writer(&mut output, &self.issues)?;
        output.write_all(b"}")?;
        output.bytes.extend_from_slice(suffix.as_bytes());
        Ok(output.bytes)
    }

    /// Bounded offline inspection. No URL fetching, embedded code execution or
    /// interpretation of paths from arbitrary event fields. Partial traces
    /// retain valid entries with an explicit issues list.
    pub fn read(root: &Path) -> Result<Self> {
        let root = std::path::absolute(root)?;
        let mut budget = 256 * 1024 * 1024 + 65536;
        let manifest: Json =
            serde_json::from_slice(&bounded(&root.join("manifest.json"), 65536, &mut budget)?)?;
        if !manifest_ok(&manifest) {
            return Err(Error::invalid("trace manifest"));
        }
        let mut issues = Vec::<String>::new();
        if manifest["finalized"] != true {
            issues.push("unfinalized".into());
        }
        let path = root.join("events.jsonl");
        if !path.try_exists()? {
            issues.push("events-missing".into());
            return Ok(Self {
                manifest,
                events: Vec::new(),
                blobs: BTreeMap::new(),
                issues,
            });
        }
        let mut input = BufReader::new(file(&path)?);
        let mut events = Vec::<Json>::new();
        let (mut previous, mut time) = (0, 0.);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let size = (&mut input)
                .take((RECORD_LIMIT + 1).min(budget) + 1)
                .read_until(b'\n', &mut buf)? as u64;
            if size == 0 {
                break;
            }
            if size > budget || size > RECORD_LIMIT + 1 || events.len() >= 100_000 {
                issues.push("reader-limit".into());
                break;
            }
            budget -= size;
            if buf.last() != Some(&b'\n') {
                issues.push("incomplete-tail".into());
                break;
            }
            let Ok(record) = serde_json::from_slice::<Json>(&buf) else {
                issues.push("invalid-record".into());
                break;
            };
            let sequence = record["sequence"].as_u64().unwrap_or(0);
            let collected = record["collectedMilliseconds"].as_f64().unwrap_or(-1.);
            if record["schemaVersion"] != 1
                || record["traceId"] != manifest["traceId"]
                || sequence <= previous
                || sequence > SEQUENCE_LIMIT
                || collected < time
                || !collected.is_finite()
                || !record["stepId"].as_str().is_some_and(|s| hex(s, 32))
                || record.get("data").is_none()
                || record["eventId"].as_str().is_none_or(|s| s.is_empty())
                || !record["type"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && s.encode_utf16().count() <= 64)
            {
                issues.push("invalid-record".into());
                break;
            }
            if sequence != previous + 1
                && (manifest["captureMode"] == "streaming"
                    || manifest["quality"]["evictedSteps"] == 0)
            {
                issues.push("sequence-gap".into());
            }
            previous = sequence;
            time = collected;
            events.push(record);
        }
        if manifest["finalized"] == true && manifest["lastSequence"] != previous {
            issues.push("sequence-incomplete".into());
        }
        let steps: HashSet<_> = events
            .iter()
            .filter(|e| e["type"] == "step.begin")
            .filter_map(|e| e["stepId"].as_str())
            .collect();
        let observations: HashSet<_> = events
            .iter()
            .filter(|e| e["type"] == "observation")
            .filter_map(|e| e["data"]["observationId"].as_str())
            .collect();
        let mut blobs = BTreeMap::new();
        for event in &events {
            let data = &event["data"];
            let ty = event["type"].as_str().unwrap();
            if ty == "step.begin"
                && !data["parentStepId"].is_null()
                && !data["parentStepId"]
                    .as_str()
                    .is_some_and(|s| steps.contains(s))
            {
                issues.push("step-outside-retention".into());
            }
            if ty == "observation"
                && let Some(a @ ("gap" | "stale" | "failed" | "partial" | "outsideRetention")) =
                    data["availability"].as_str()
            {
                issues.push(format!("observation-{a}"));
            }
            if ty == "assertion.evaluation"
                && data["observations"].as_array().is_some_and(|a| {
                    a.iter()
                        .any(|v| !v.as_str().is_some_and(|s| observations.contains(s)))
                })
            {
                issues.push("observation-outside-retention".into());
            }
            if !matches!(ty, "observation" | "attachment") || data["blob"].is_null() {
                continue;
            }
            let Some(name) = data["blob"].as_str() else {
                issues.push("invalid-blob-reference".into());
                continue;
            };
            if blobs.contains_key(name) {
                continue;
            }
            match blob(&root, name, &mut budget) {
                Ok(value) => {
                    blobs.insert(name.to_string(), value);
                }
                Err(e) => issues.push(
                    match e.operation {
                        "invalid-blob-reference" | "blob-hash-mismatch" | "reader-limit" => {
                            e.operation
                        }
                        _ => "blob-unavailable",
                    }
                    .into(),
                ),
            }
        }
        // Match the managed reader's distinct, first-seen issue list. Each
        // missing observation remains present separately in the event stream.
        let mut seen = HashSet::new();
        issues.retain(|issue| seen.insert(issue.clone()));
        Ok(Self {
            manifest,
            events,
            blobs,
            issues,
        })
    }
}

struct HtmlBuffer {
    bytes: Vec<u8>,
    limit: usize,
}
impl std::io::Write for HtmlBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        // A string (including a JSON property name) must never close the
        // data element or start a tag. Only the hash-pinned viewer executes.
        for &byte in bytes {
            let encoded = if byte == b'<' {
                br"\u003c".as_slice()
            } else {
                std::slice::from_ref(&byte)
            };
            if self.bytes.len().saturating_add(encoded.len()) > self.limit {
                return Err(std::io::Error::other("report limit"));
            }
            self.bytes.extend_from_slice(encoded);
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
