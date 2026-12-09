//! The recognition models, fetched from addresses whose bytes cannot change and checked byte
//! for byte: the hub refuses any file whose size or SHA-256 differs from the table below.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures_util::StreamExt;
use nidoo_api::{DownloadView, JobState, STT_MODEL_ID};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::sync::watch;

use super::SttError;
use crate::assist::tts::download::{CHUNK_TIMEOUT, DISK_MARGIN_BYTES, free_bytes};

/// Where files are checked before they move into place.
const STAGING_DIR: &str = ".staging";
/// The model folder's files inside the staging folder.
const STAGED_MODEL: &str = "model";

/// One file the hub keeps, with its exact size and SHA-256.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedFile {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

/// Where a fetched file goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Into the recognition model's folder.
    Model,
    /// To the end-of-phrase model's path.
    Vad,
}

/// One file to fetch, from `url`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    pub url: String,
    pub place: Place,
    pub file: PinnedFile,
}

/// Parakeet TDT 0.6B v3 (int8) and Silero VAD.
///
/// Parakeet comes from one commit of its Hugging Face mirror, never from the sherpa-onnx
/// release: that release's archive was re-uploaded with other bytes on 2026-11-07, which
/// broke every new install (T-443). A commit's files never change.
pub fn pinned_models() -> Vec<Pinned> {
    const PARAKEET: &str = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/2bda32ec70b097a55adaa07d9a7173915b43cc78";
    const RELEASE: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models";
    let model = |name: &str, size: u64, sha256: &str| Pinned {
        url: format!("{PARAKEET}/{name}"),
        place: Place::Model,
        file: PinnedFile {
            name: name.to_owned(),
            size,
            sha256: sha256.to_owned(),
        },
    };
    vec![
        model(
            "encoder.int8.onnx",
            652_184_281,
            "acfc2b4456377e15d04f0243af540b7fe7c992f8d898d751cf134c3a55fd2247",
        ),
        model(
            "decoder.int8.onnx",
            11_845_275,
            "179e50c43d1a9de79c8a24149a2f9bac6eb5981823f2a2ed88d655b24248db4e",
        ),
        model(
            "joiner.int8.onnx",
            6_355_277,
            "3164c13fc2821009440d20fcb5fdc78bff28b4db2f8d0f0b329101719c0948b3",
        ),
        model(
            "tokens.txt",
            93_939,
            "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
        ),
        Pinned {
            url: format!("{RELEASE}/silero_vad.onnx"),
            place: Place::Vad,
            file: PinnedFile {
                name: "silero_vad.onnx".to_owned(),
                size: 643_854,
                sha256: "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6"
                    .to_owned(),
            },
        },
    ]
}

struct Job {
    view: DownloadView,
    cancel: watch::Sender<bool>,
}

type Shared = Arc<Mutex<Option<Job>>>;

fn update(job: &Shared, f: impl FnOnce(&mut DownloadView)) {
    if let Some(j) = job.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        f(&mut j.view);
    }
}

/// The one model download speech input runs at a time.
pub struct SttModels {
    job: Shared,
    free: fn(&Path) -> Option<u64>,
}

impl Default for SttModels {
    fn default() -> Self {
        Self::with_free(free_bytes)
    }
}

impl SttModels {
    /// With another free-space probe (tests).
    pub fn with_free(free: fn(&Path) -> Option<u64>) -> SttModels {
        SttModels {
            job: Shared::default(),
            free,
        }
    }

    /// Starts fetching `pinned` into `model_dir` (archives) and `vad` (a plain file), with
    /// `root` for the part file and the staging folder; `done` runs once all is in place.
    pub fn start(
        &self,
        root: &Path,
        model_dir: PathBuf,
        vad: PathBuf,
        pinned: Vec<Pinned>,
        done: impl FnOnce() + Send + 'static,
    ) -> Result<DownloadView, SttError> {
        let mut guard = self.job.lock().unwrap_or_else(|e| e.into_inner());
        if guard
            .as_ref()
            .is_some_and(|j| j.view.state == JobState::Running)
        {
            return Err(SttError::Conflict("a download is already running".into()));
        }
        let view = DownloadView {
            model: STT_MODEL_ID.to_owned(),
            state: JobState::Running,
            done: 0,
            total: 0,
            file: String::new(),
            error: None,
        };
        let (cancel, mut cancelled) = watch::channel(false);
        *guard = Some(Job {
            view: view.clone(),
            cancel,
        });
        drop(guard);
        let ctx = Ctx {
            job: self.job.clone(),
            root: root.to_owned(),
            model_dir,
            vad,
            free: self.free,
        };
        tokio::spawn(async move {
            let outcome = tokio::select! {
                r = ctx.run(&pinned) => Some(r),
                _ = cancelled.wait_for(|c| *c) => None,
            };
            ctx.clean();
            match outcome {
                Some(Ok(())) => {
                    done();
                    update(&ctx.job, |v| v.state = JobState::Done);
                }
                Some(Err(e)) => update(&ctx.job, |v| {
                    v.state = JobState::Failed;
                    v.error = Some(e.to_string());
                }),
                None => update(&ctx.job, |v| v.state = JobState::Cancelled),
            }
        });
        Ok(view)
    }

    /// The running job, or the last finished one.
    pub fn current(&self) -> Option<DownloadView> {
        self.job
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|j| j.view.clone())
    }

    /// Stops the running job; `NotFound` when none runs.
    pub fn cancel(&self) -> Result<(), SttError> {
        match self.job.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            Some(j) if j.view.state == JobState::Running => {
                let _ = j.cancel.send(true);
                Ok(())
            }
            _ => Err(SttError::NotFound("no download is running".into())),
        }
    }
}

struct Ctx {
    job: Shared,
    root: PathBuf,
    model_dir: PathBuf,
    vad: PathBuf,
    free: fn(&Path) -> Option<u64>,
}

impl Ctx {
    fn staging(&self) -> PathBuf {
        self.root.join(STAGING_DIR)
    }

    /// Removes the staging folder, whatever happened.
    fn clean(&self) {
        let _ = std::fs::remove_dir_all(self.staging());
    }

    /// Fetches and checks every file into the staging folder, then moves them into place:
    /// nothing is installed unless every file matched.
    async fn run(&self, pinned: &[Pinned]) -> Result<(), SttError> {
        let total: u64 = pinned.iter().map(|p| p.file.size).sum();
        let need = total + DISK_MARGIN_BYTES;
        std::fs::create_dir_all(&self.root).map_err(|e| SttError::Io(e.to_string()))?;
        match (self.free)(&self.root) {
            Some(free) if free < need => return Err(SttError::NoSpace { need, free }),
            Some(_) => {}
            None => tracing::warn!("cannot tell the free disk space; skipping the check"),
        }
        update(&self.job, |v| v.total = total);
        let staging = self.staging();
        let staged_model = staging.join(STAGED_MODEL);
        std::fs::create_dir_all(&staged_model).map_err(|e| SttError::Io(e.to_string()))?;
        let staged = |p: &Pinned| match p.place {
            Place::Model => staged_model.join(&p.file.name),
            Place::Vad => staging.join(&p.file.name),
        };
        for p in pinned {
            let target = staged(p);
            self.fetch(p, &target).await?;
            check(&target, &p.file)?;
        }
        if pinned.iter().any(|p| p.place == Place::Model) {
            let _ = std::fs::remove_dir_all(&self.model_dir);
            std::fs::rename(&staged_model, &self.model_dir)
                .map_err(|e| SttError::Io(format!("install the model: {e}")))?;
        }
        for p in pinned.iter().filter(|p| p.place == Place::Vad) {
            std::fs::rename(staged(p), &self.vad)
                .map_err(|e| SttError::Io(format!("install {}: {e}", p.file.name)))?;
        }
        Ok(())
    }

    /// Writes `p` to `target`, refusing more bytes than pinned.
    async fn fetch(&self, p: &Pinned, target: &Path) -> Result<(), SttError> {
        let name = p.file.name.clone();
        update(&self.job, |v| v.file = name.clone());
        let resp = reqwest::get(&p.url)
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| SttError::Upstream(format!("{name}: {e}")))?;
        let mut out = tokio::fs::File::create(target)
            .await
            .map_err(|e| SttError::Io(format!("write {name}: {e}")))?;
        let mut stream = resp.bytes_stream();
        let mut got = 0u64;
        loop {
            let next = tokio::time::timeout(CHUNK_TIMEOUT, stream.next())
                .await
                .map_err(|_| SttError::Upstream(format!("{name}: the server stopped sending")))?;
            let Some(chunk) = next else { break };
            let chunk = chunk.map_err(|e| SttError::Upstream(format!("{name}: {e}")))?;
            got += chunk.len() as u64;
            if got > p.file.size {
                return Err(SttError::Invalid(format!("{name} is bigger than expected")));
            }
            out.write_all(&chunk)
                .await
                .map_err(|e| SttError::Io(format!("write {name}: {e}")))?;
            update(&self.job, |v| v.done += chunk.len() as u64);
        }
        out.flush().await.map_err(|e| SttError::Io(e.to_string()))?;
        out.sync_all()
            .await
            .map_err(|e| SttError::Io(format!("write {name}: {e}")))?;
        Ok(())
    }
}

/// Refuses a file whose size or SHA-256 is not the pinned one.
fn check(path: &Path, file: &PinnedFile) -> Result<(), SttError> {
    let io = |e: std::io::Error| SttError::Io(format!("read {}: {e}", file.name));
    let mut reader = std::fs::File::open(path).map_err(io)?;
    let mut hash = Sha256::new();
    let mut size = 0u64;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = reader.read(&mut buf).map_err(io)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        hash.update(&buf[..n]);
    }
    let sha: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if size != file.size || sha != file.sha256 {
        return Err(SttError::Invalid(format!(
            "{} does not match its pinned size and SHA-256",
            file.name
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
