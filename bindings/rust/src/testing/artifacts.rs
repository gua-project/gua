use super::*;
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Raw UTF-8 inputs preserve duplicate-key diagnostics and decimal precision.
/// The result bytes are the canonical, masked actual document, including LF.
pub fn snapshot(
    ui: &str,
    world: Option<&str>,
    baseline: Option<&str>,
    options: &Json,
) -> Result<Report> {
    check_build()?;
    let mut s = Strings::default();
    Report::take("snapshot", unsafe {
        gua_testing_snapshot_v1(
            s.put(ui)?,
            s.optional(world)?,
            s.optional(baseline)?,
            s.put(&options.to_string())?,
        )
    })
}

#[derive(Clone, Copy)]
pub struct Rgba<'a> {
    pub pixels: &'a [u8],
    pub width: u32,
    pub height: u32,
}
pub fn compare_rgba(
    expected: Option<Rgba<'_>>,
    actual: Rgba<'_>,
    options: &Json,
) -> Result<Report> {
    check_build()?;
    let options = cstr(&options.to_string())?;
    let (bytes, n, w, h) = expected.map_or((ptr::null(), 0, 0, 0), |r| {
        (r.pixels.as_ptr(), r.pixels.len(), r.width, r.height)
    });
    Report::take("compare RGBA", unsafe {
        gua_testing_compare_rgba_v1(
            bytes,
            n,
            w,
            h,
            actual.pixels.as_ptr(),
            actual.pixels.len(),
            actual.width,
            actual.height,
            options.as_ptr(),
        )
    })
}
pub fn compare_png(expected: Option<&[u8]>, actual: &[u8], options: &Json) -> Result<Report> {
    check_build()?;
    let options = cstr(&options.to_string())?;
    let (bytes, n) = expected.map_or((ptr::null(), 0), |p| (p.as_ptr(), p.len()));
    Report::take("compare PNG", unsafe {
        gua_testing_compare_png_v1(bytes, n, actual.as_ptr(), actual.len(), options.as_ptr())
    })
}
pub fn redact(data: &Json, secrets: &Json, sensitive: bool) -> Result<Json> {
    check_build()?;
    let (input, keys) = (cstr(&data.to_string())?, cstr(&secrets.to_string())?);
    Ok(Report::take("redact", unsafe {
        gua_testing_redact_v1(input.as_ptr(), keys.as_ptr(), sensitive.into())
    })?
    .into_json())
}

static NEXT: AtomicU64 = AtomicU64::new(1);
fn unique_name() -> String {
    format!(
        "gua-{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}
pub(super) fn save(path: &Path, content: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or(Error::invalid("file path"))?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(unique_name());
    let mut f = fs::File::create_new(&temp)?;
    let result = (|| {
        f.write_all(content)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    Ok(result?)
}
fn maybe_read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn run_directory(root: &Path) -> Result<PathBuf> {
    fs::create_dir_all(root)?;
    let dir = root.join(unique_name());
    fs::create_dir(&dir)?;
    Ok(dir)
}

#[cfg(all(test, feature = "execution"))]
#[test]
fn unsuccessful_baseline_replacement_never_publishes_update_success() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut baseline = Baseline::new(root.path().join("target"), root.path().join("output"));
    baseline.mode = BaselineMode::Update;
    let output = run_directory(&baseline.artifacts)?;
    let fixture: Json = serde_json::from_str(include_str!(
        "../../../../protocol/fixtures/testing-v1.json"
    ))?;
    let png: Vec<u8> = serde_json::from_value(fixture["png"].clone())?;
    let report = compare_png(None, &png, &json!({}))?;
    // Inject a destination conflict between the read and commit. A file
    // cannot atomically replace an existing directory on any desktop RID.
    fs::create_dir(&baseline.path)?;
    let error = baseline
        .finish(report, output.clone(), Some(&png))
        .unwrap_err();
    assert_eq!(error.code, status::STORAGE);
    assert!(baseline.path.is_dir());
    assert!(!output.join("comparison.json").exists());
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaselineMode {
    Compare,
    Update,
}
/// Paths are caller-owned, not derived from untrusted labels. No update by
/// default, including when a baseline is missing or CI variables are set.
pub struct Baseline {
    pub path: PathBuf,
    pub artifacts: PathBuf,
    pub mode: BaselineMode,
}
#[derive(Debug)]
pub struct Comparison {
    pub report: Report,
    pub updated: bool,
    pub directory: PathBuf,
}
impl Comparison {
    pub fn require_match(&self) -> Result<()> {
        if self.updated {
            Ok(())
        } else {
            self.report.require_match()
        }
    }
}
impl Baseline {
    pub fn new(path: impl Into<PathBuf>, artifacts: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            artifacts: artifacts.into(),
            mode: BaselineMode::Compare,
        }
    }
    fn finish(
        &self,
        report: Report,
        directory: PathBuf,
        content: Option<&[u8]>,
    ) -> Result<Comparison> {
        let updated = self.mode == BaselineMode::Update;
        let mut summary = report.details.clone();
        summary["baselineUpdated"] = updated.into();
        if updated {
            // Do not publish successful evidence until the replacement
            // actually committed in the caller's baseline directory.
            save(&self.path, content.unwrap_or_else(|| report.bytes()))?;
            summary["matched"] = true.into();
            summary["reason"] = "baseline_updated".into();
        }
        save(
            &directory.join("comparison.json"),
            summary.to_string().as_bytes(),
        )?;
        Ok(Comparison {
            report,
            updated,
            directory,
        })
    }
    pub fn semantic(&self, ui: &str, world: Option<&str>, options: &Json) -> Result<Comparison> {
        let original = maybe_read(&self.path)?;
        let baseline = original
            .as_deref()
            .map(std::str::from_utf8)
            .transpose()
            .map_err(|_| Error::invalid("baseline UTF-8"))?;
        let report = snapshot(ui, world, baseline, options)?;
        let dir = run_directory(&self.artifacts)?;
        // Never write unmasked inputs. Only use shared normalization outputs.
        save(&dir.join("actual.json"), report.bytes())?;
        if !report.details["expected"].is_null() {
            save(
                &dir.join("expected.json"),
                report.details["expected"].to_string().as_bytes(),
            )?;
        }
        save(
            &dir.join("diff.json"),
            report.details["differences"].to_string().as_bytes(),
        )?;
        self.finish(report, dir, None)
    }
    /// Comparison masks affect counts and diffs, not the saved PNG images.
    /// Supply only authorized images and a private artifact directory.
    pub fn visual(&self, actual: &[u8], options: &Json) -> Result<Comparison> {
        let expected = maybe_read(&self.path)?;
        let report = compare_png(expected.as_deref(), actual, options)?;
        let dir = run_directory(&self.artifacts)?;
        save(&dir.join("actual.png"), actual)?;
        if let Some(image) = expected {
            save(&dir.join("expected.png"), &image)?;
        }
        if !report.bytes().is_empty() {
            save(&dir.join("diff.png"), report.bytes())?;
        }
        self.finish(report, dir, Some(actual))
    }
}

/// Save diagnostics only after shared masking. The primary error remains
/// available even if redaction, fetching the host state or storage fails.
pub fn save_diagnostics(
    root: &Path,
    primary: &Error,
    diagnostics: &Json,
    secrets: &Json,
) -> Result<PathBuf> {
    let data = json!({"operation":primary.operation,"code":primary.code,"requestId":primary.request_id,"failure":primary.details,"diagnostics":diagnostics});
    let safe = redact(&data, secrets, false)?;
    let directory = run_directory(root)?;
    save(
        &directory.join("diagnostics.json"),
        safe.to_string().as_bytes(),
    )?;
    Ok(directory)
}

pub fn validate_recording(raw: &str) -> Result<Report> {
    check_build()?;
    let s = cstr(raw)?;
    Report::take("recording", unsafe { gua_testing_recording_v1(s.as_ptr()) })
}

/// Only confirmed actions can be appended. A validated v2 recording can
/// also be loaded, saved and replayed without converting it to v1.
#[derive(Clone)]
pub struct Recording(Json);
impl Default for Recording {
    fn default() -> Self {
        Self(json!({"schemaVersion":1,"steps":[]}))
    }
}
impl Recording {
    /// Reconstruct UI v1 steps from an exported history. An unpaired or
    /// legacy-timed operation is not evidence of successful execution.
    pub fn import_diagnostics(raw: &str) -> Result<(Self, Json)> {
        check_build()?;
        let input = cstr(raw)?;
        let result = Report::take("import diagnostics", unsafe {
            gua_testing_import_diagnostics_v1(input.as_ptr())
        })?;
        let recording = Self(serde_json::from_slice(result.bytes())?);
        Ok((recording, result.into_json()))
    }
    pub fn parse(raw: &str) -> Result<Self> {
        let validated = validate_recording(raw)?;
        Ok(Self(serde_json::from_slice(validated.bytes())?))
    }
    pub fn load(path: &Path) -> Result<Self> {
        Self::parse(&fs::read_to_string(path)?)
    }
    pub fn document(&self) -> &Json {
        &self.0
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        let valid = validate_recording(&self.0.to_string())?;
        save(path, valid.bytes())
    }
    pub fn append(
        &mut self,
        action: &Report,
        offset: Duration,
        secret_key: Option<&str>,
        condition: Option<&str>,
    ) -> Result<()> {
        let offset = offset
            .as_millis()
            .try_into()
            .map_err(|_| Error::invalid("offset"))?;
        let mut s = Strings::default();
        let step = Report::take("record step", unsafe {
            gua_testing_record_step_v1(
                action.raw.0.as_ptr(),
                offset,
                s.optional(secret_key)?,
                s.optional(condition)?,
            )
        })?;
        let steps = self.0["steps"].as_array_mut().unwrap();
        if steps.last().is_some_and(|last| {
            last["relativeMilliseconds"]
                .as_i64()
                .is_some_and(|n| n > offset)
        }) {
            return Err(Error::invalid("decreasing offset"));
        }
        let input = step.details()["action"] == "game_input";
        steps.push(step.into_json());
        if input {
            self.0["schemaVersion"] = 2.into();
        }
        Ok(())
    }
}

impl Client {
    /// Pass v1/v2 Recording JSON unchanged. Mixed input requires
    /// allowGameInput and confirmations in options, never in the document.
    pub fn replay(&self, raw: &str, options: &Json, secrets: &Json, wait: &Wait) -> Result<Report> {
        let recording = cstr(raw)?;
        let options = cstr(&wait.apply(options.clone())?.to_string())?;
        let secrets = cstr(&secrets.to_string())?;
        self.call("replay", |client| unsafe {
            gua_testing_replay_v1(
                client,
                recording.as_ptr(),
                options.as_ptr(),
                secrets.as_ptr(),
                wait.token(),
            )
        })
    }
    pub fn replay_async(
        &self,
        raw: String,
        options: Json,
        secrets: Json,
        wait: &Wait,
    ) -> Result<Pending> {
        self.background(wait, move |client, wait| {
            client.replay(&raw, &options, &secrets, wait)
        })
    }
}
