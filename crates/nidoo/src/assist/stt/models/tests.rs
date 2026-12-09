use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Serves `files` by path, as many requests as come; counts the requests.
async fn serve(files: Vec<(&'static str, Vec<u8>)>) -> (String, Arc<AtomicUsize>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            counter.fetch_add(1, Ordering::SeqCst);
            let files = files.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("").to_owned();
                let reply = match files.iter().find(|(p, _)| *p == path) {
                    Some((_, body)) => {
                        let mut r = format!(
                            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        r.extend_from_slice(body);
                        r
                    }
                    None => {
                        b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                            .to_vec()
                    }
                };
                let _ = sock.write_all(&reply).await;
            });
        }
    });
    (base, hits)
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn file(name: &str, body: &[u8]) -> PinnedFile {
    PinnedFile {
        name: name.into(),
        size: body.len() as u64,
        sha256: sha(body),
    }
}

fn pinned(base: &str) -> Vec<Pinned> {
    let at = |place: Place, name: &str, body: &[u8]| Pinned {
        url: format!("{base}/{name}"),
        place,
        file: file(name, body),
    };
    vec![
        at(Place::Model, "encoder.int8.onnx", b"enc"),
        at(Place::Model, "tokens.txt", b"tok"),
        at(Place::Vad, "silero_vad.onnx", b"vad"),
    ]
}

/// Everything `pinned` asks for, as served.
fn good() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("/encoder.int8.onnx", b"enc".to_vec()),
        ("/tokens.txt", b"tok".to_vec()),
        ("/silero_vad.onnx", b"vad".to_vec()),
    ]
}

/// `good`, with `path` served as `body` instead (or not at all, for `None`).
fn with(path: &str, body: Option<&[u8]>) -> Vec<(&'static str, Vec<u8>)> {
    good()
        .into_iter()
        .filter_map(|(p, b)| match p == path {
            true => body.map(|b| (p, b.to_vec())),
            false => Some((p, b)),
        })
        .collect()
}

/// Runs a download of `pinned` from `files` into `dir`, to its end.
async fn download(dir: &Path, files: Vec<(&'static str, Vec<u8>)>) -> DownloadView {
    let (base, _) = serve(files).await;
    let models = SttModels::with_free(plenty);
    let (model_dir, vad) = layout(dir);
    models
        .start(dir, model_dir, vad, pinned(&base), || {})
        .unwrap();
    wait_done(&models).await
}

fn plenty(_: &Path) -> Option<u64> {
    Some(u64::MAX)
}

fn tiny(_: &Path) -> Option<u64> {
    Some(10)
}

async fn wait_done(models: &SttModels) -> DownloadView {
    for _ in 0..200 {
        if let Some(v) = models.current()
            && v.state != JobState::Running
        {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the download never ended")
}

fn layout(dir: &Path) -> (PathBuf, PathBuf) {
    (dir.join("model"), dir.join("silero_vad.onnx"))
}

#[tokio::test]
async fn download_installs_every_file() {
    let (base, _) = serve(good()).await;
    let dir = tempfile::tempdir().unwrap();
    let models = SttModels::with_free(plenty);
    let done = Arc::new(AtomicUsize::new(0));
    let flag = done.clone();
    let (model_dir, vad) = layout(dir.path());
    models
        .start(
            dir.path(),
            model_dir.clone(),
            vad.clone(),
            pinned(&base),
            move || {
                flag.fetch_add(1, Ordering::SeqCst);
            },
        )
        .unwrap();
    let view = wait_done(&models).await;
    assert_eq!(view.state, JobState::Done, "{view:?}");
    assert_eq!((view.done, view.total), (9, 9), "{view:?}");
    assert_eq!(
        std::fs::read(model_dir.join("encoder.int8.onnx")).unwrap(),
        b"enc"
    );
    assert_eq!(std::fs::read(model_dir.join("tokens.txt")).unwrap(), b"tok");
    assert_eq!(std::fs::read(&vad).unwrap(), b"vad");
    assert_eq!(done.load(Ordering::SeqCst), 1);
    let left: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(left.len(), 2, "no staging left: {left:?}");
}

#[tokio::test]
async fn download_replaces_an_old_model() {
    let dir = tempfile::tempdir().unwrap();
    let (model_dir, _) = layout(dir.path());
    std::fs::create_dir_all(&model_dir).unwrap();
    std::fs::write(model_dir.join("stale.onnx"), b"old").unwrap();
    let view = download(dir.path(), good()).await;
    assert_eq!(view.state, JobState::Done, "{view:?}");
    assert!(!model_dir.join("stale.onnx").exists());
    assert!(model_dir.join("tokens.txt").is_file());
}

#[tokio::test]
async fn wrong_hash_fails_and_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let view = download(dir.path(), with("/encoder.int8.onnx", Some(b"ENC"))).await;
    assert_eq!(view.state, JobState::Failed);
    assert!(view.error.unwrap().contains("encoder.int8.onnx"));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn a_bigger_file_is_cut_off() {
    let dir = tempfile::tempdir().unwrap();
    let view = download(dir.path(), with("/tokens.txt", Some(b"tokens!"))).await;
    assert_eq!(view.state, JobState::Failed);
    assert!(view.error.unwrap().contains("bigger than expected"));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn a_late_failure_installs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (model_dir, _) = layout(dir.path());
    std::fs::create_dir_all(&model_dir).unwrap();
    std::fs::write(model_dir.join("tokens.txt"), b"old").unwrap();
    let view = download(dir.path(), with("/silero_vad.onnx", None)).await;
    assert_eq!(view.state, JobState::Failed);
    assert!(view.error.unwrap().contains("silero_vad.onnx"));
    assert_eq!(std::fs::read(model_dir.join("tokens.txt")).unwrap(), b"old");
    assert!(!model_dir.join("encoder.int8.onnx").exists());
    let left: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(left, ["model"], "no staging left");
}

#[tokio::test]
async fn not_enough_space_is_refused_before_any_byte() {
    let (base, hits) = serve(vec![]).await;
    let dir = tempfile::tempdir().unwrap();
    let models = SttModels::with_free(tiny);
    let (model_dir, vad) = layout(dir.path());
    models
        .start(dir.path(), model_dir, vad, pinned(&base), || {})
        .unwrap();
    let view = wait_done(&models).await;
    assert_eq!(view.state, JobState::Failed);
    assert!(view.error.unwrap().contains("not enough disk space"));
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn cancel_removes_the_staging_folder() {
    // A server that sends the headers and a few bytes, then nothing.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let _ = sock.read(&mut buf).await;
        let _ = sock
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 1000000\r\n\r\nen")
            .await;
        tokio::time::sleep(Duration::from_secs(30)).await;
    });
    let dir = tempfile::tempdir().unwrap();
    let models = SttModels::with_free(plenty);
    let (model_dir, vad) = layout(dir.path());
    models
        .start(dir.path(), model_dir, vad, pinned(&base), || {})
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        matches!(
            models.start(
                dir.path(),
                dir.path().join("m"),
                dir.path().join("v"),
                Vec::new(),
                || {}
            ),
            Err(SttError::Conflict(_))
        ),
        "second download while running"
    );
    models.cancel().unwrap();
    let view = wait_done(&models).await;
    assert_eq!(view.state, JobState::Cancelled);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    assert!(matches!(models.cancel(), Err(SttError::NotFound(_))));
}

#[test]
fn the_pinned_models_are_the_spec_ones() {
    let all = pinned_models();
    let model: Vec<&Pinned> = all.iter().filter(|p| p.place == Place::Model).collect();
    let names: Vec<&str> = model.iter().map(|p| p.file.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "encoder.int8.onnx",
            "decoder.int8.onnx",
            "joiner.int8.onnx",
            "tokens.txt"
        ]
    );
    // One commit of the Hugging Face mirror: an address whose bytes can never change.
    for p in &model {
        assert_eq!(
            p.url,
            format!(
                "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/2bda32ec70b097a55adaa07d9a7173915b43cc78/{}",
                p.file.name
            )
        );
    }
    assert_eq!(
        model[2].file.sha256,
        "3164c13fc2821009440d20fcb5fdc78bff28b4db2f8d0f0b329101719c0948b3"
    );
    let vad: Vec<&Pinned> = all.iter().filter(|p| p.place == Place::Vad).collect();
    assert_eq!(vad.len(), 1);
    assert_eq!(
        vad[0].file.sha256,
        "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6"
    );
}
