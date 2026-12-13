use super::*;
use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Seek},
    process::Stdio,
};

/// A snapshot of tracked regular files only. May outlive the temporary checkout.
#[derive(Clone)]
pub struct CheckoutSources {
    prefix: String,
    files: Arc<HashSet<String>>,
}
impl CheckoutSources {
    pub fn resolve(&self, path: &str) -> Option<String> {
        let path = path.replace('\\', "/");
        let prefix = path.get(..self.prefix.len())?;
        if prefix != self.prefix && !(cfg!(windows) && prefix.eq_ignore_ascii_case(&self.prefix)) {
            return None;
        }
        let relative = &path[prefix.len()..];
        if relative.len() > 1024
            || relative.contains(':')
            || relative.chars().any(char::is_control)
            || relative
                .split('/')
                .any(|part| matches!(part, "" | "." | ".." | "~"))
            || !self.files.contains(relative)
        {
            return None;
        }
        Some(relative.to_owned())
    }
}

/// Repository and trusted ref must come from the host, independently of the
/// requested commit. The build callback publishes outside this checkout.
pub struct GitBuild {
    pub repository: String,
    pub trusted_ref: String,
    pub commit_sha: String,
    pub scratch_root: PathBuf,
    pub capture_sources: bool,
}
fn valid_repository(repo: &str) -> bool {
    if Path::new(repo).is_absolute() {
        return true;
    }
    let Some((owner, name)) = repo
        .strip_prefix("https://github.com/")
        .and_then(|s| s.split_once('/'))
    else {
        return false;
    };
    !owner.is_empty()
        && !name.is_empty()
        && !name.starts_with('.')
        && owner
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
}
impl GitBuild {
    pub fn acquire(
        &self,
        deadline: &Deadline,
        build: impl FnOnce(&Path, &str, &Deadline) -> Result<Product>,
    ) -> Result<Product> {
        deadline.remaining()?;
        if !self.scratch_root.is_absolute()
            || !valid_repository(&self.repository)
            || !hex(&self.commit_sha, 40)
            || !(self.trusted_ref.starts_with("refs/heads/")
                || self.trusted_ref.starts_with("refs/tags/"))
        {
            return Err(Error::invalid("trusted checkout"));
        }
        fs::create_dir_all(&self.scratch_root)?;
        let temp = tempfile::Builder::new()
            .prefix("checkout-")
            .tempdir_in(&self.scratch_root)?;
        let root = temp.path();
        let git = |args: &[&str], out: Stdio| -> Result<()> {
            deadline.remaining()?;
            let mut command = Command::new("git");
            for key in [
                "GIT_DIR",
                "GIT_WORK_TREE",
                "GIT_COMMON_DIR",
                "GIT_INDEX_FILE",
                "GIT_OBJECT_DIRECTORY",
                "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            ] {
                command.env_remove(key);
            }
            let mut child = command
                .args(args)
                .current_dir(root)
                .env("GIT_TERMINAL_PROMPT", "0")
                .stdin(Stdio::null())
                .stdout(out)
                .stderr(Stdio::null())
                .group_spawn()?;
            match wait_for_exit(&mut child, deadline) {
                Ok(status) if status.success() => Ok(()),
                Ok(_) => Err(Error::new("git checkout", status::REJECTED)),
                Err(e) => {
                    stop(&mut child)?;
                    Err(e)
                }
            }
        };
        for args in [
            &["check-ref-format", self.trusted_ref.as_str()][..],
            &["init", "--quiet", "--template="],
            &[
                "fetch",
                "--no-tags",
                "--no-recurse-submodules",
                "--",
                &self.repository,
                &self.trusted_ref,
            ],
            &["update-ref", "refs/heads/verified-build", &self.commit_sha],
            &[
                "merge-base",
                "--is-ancestor",
                &self.commit_sha,
                "FETCH_HEAD",
            ],
            &["checkout", "--quiet", "--detach", &self.commit_sha],
        ] {
            git(args, Stdio::null())?;
        }
        let sources = if self.capture_sources {
            let mut file = tempfile::tempfile_in(&self.scratch_root)?;
            git(
                &["ls-tree", "-rz", &self.commit_sha],
                file.try_clone()?.into(),
            )?;
            file.rewind()?;
            let mut files = HashSet::new();
            for line in BufReader::new(file).split(0) {
                deadline.remaining()?;
                let Ok(line) = String::from_utf8(line?) else {
                    continue;
                };
                if line.starts_with("100")
                    && let Some((_, name)) = line.split_once('\t')
                    && !name.contains(['\\', '\u{fffd}'])
                {
                    files.insert(name.to_owned());
                }
            }
            Some(CheckoutSources {
                prefix: format!("{}/", root.to_string_lossy().replace('\\', "/")),
                files: Arc::new(files),
            })
        } else {
            None
        };
        deadline.remaining()?;
        let mut product = build(root, &self.commit_sha, deadline)?;
        if product
            .commit_sha
            .as_ref()
            .is_some_and(|s| !s.eq_ignore_ascii_case(&self.commit_sha))
        {
            return Err(Error::new("build commit mismatch", status::REJECTED));
        }
        product.commit_sha = Some(self.commit_sha.clone());
        product.sources = sources;
        temp.close()?;
        deadline.remaining()?;
        Ok(product)
    }
}
