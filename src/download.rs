use crate::{Client, captcha, covers::Covers};
use crate::{
    Event, Result, Sender,
    library::{Song, api_error},
};
use id3::{Tag, TagLike, Version, frame::PictureType};
use reqwest::{Client as Http, Response, StatusCode, Url, redirect::Policy};
use std::sync::{Arc, Mutex};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    time::{Duration, Instant},
};
use tempfile::Builder;
use yamuse::models::DownloadInfo;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Saved,
    WithoutCover,
    Existing,
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Progress {
    pub row: usize,
    pub done: u64,
    pub size: Option<u64>,
    pub rate: f32,
}

/// Keep per-track fractions separate. A fast file can finish before a slow one.
pub struct Batch {
    pub count: usize,
    pub complete: usize,
    pub active: std::collections::BTreeMap<usize, Progress>,
}
impl Batch {
    pub fn new(count: usize) -> Self {
        Self {
            count,
            complete: 0,
            active: Default::default(),
        }
    }
    pub fn update(&mut self, p: Progress) {
        self.active.insert(p.row, p);
    }
    pub fn finish(&mut self, row: usize) {
        self.active.remove(&row);
        self.complete += 1;
    }
    pub fn total_fraction(&self) -> f64 {
        if self.count == 0 {
            return 0.;
        }
        let partial: f64 = self
            .active
            .values()
            .map(|p| f64::from(p.fraction().unwrap_or_default()).min(0.999))
            .sum();
        ((self.complete as f64 + partial) / self.count as f64).min(1.)
    }
    pub fn overall_text(&self) -> String {
        let pct = (self.total_fraction() * 1000.).floor() as u32;
        if pct.is_multiple_of(10) {
            format!("Всего  {}%", pct / 10)
        } else {
            format!("Всего  {},{}%", pct / 10, pct % 10)
        }
    }
    pub fn speed(&self) -> f32 {
        self.active
            .values()
            .filter(|p| p.fraction() != Some(1.))
            .map(|p| p.rate)
            .sum()
    }
}
impl Progress {
    pub fn fraction(&self) -> Option<f32> {
        self.size
            .filter(|s| *s > 0)
            .map(|s| (self.done as f32 / s as f32).min(1.0))
    }
    pub fn text(&self) -> String {
        if self.fraction() == Some(1.0) {
            return "Сохранение…".to_string();
        }
        if self.done == 0 && self.size.is_none() {
            return "Подготовка…".to_string();
        }
        let amount = self
            .fraction()
            .map(|f| format!("{}%", (f * 100.0) as u32))
            .unwrap_or_else(|| format!("{:.1} МБ", self.done as f32 / 1e6));
        let speed = if self.rate > 0.0 {
            format!("  ·  {:.1} МБ/с", self.rate / 1e6)
        } else {
            String::new()
        };
        format!("{amount}{speed}")
    }
}

fn filename(song: &Song) -> String {
    let mut budget = 135;
    let base: String = song
        .label
        .chars()
        .take_while(|c| {
            budget -= c.len_utf16() as i32;
            budget >= 0
        })
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let base = base.trim_matches([' ', '.']);
    let stem = base.split('.').next().unwrap_or("").trim().to_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
    ) || ((stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.chars().count() == 4);
    let prefix = if device { "_" } else { "" };
    let id: String = song
        .id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(90)
        .collect();
    format!("{prefix}{base} [{id}].mp3")
}

fn permitted(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.host_str().is_some_and(|h| {
            [
                "yandex.net",
                "yandex.ru",
                "yandex.com",
                "yandexcloud.net",
                "yandexcdn.net",
                "yandexmusic.net",
            ]
            .iter()
            .any(|d| h == *d || h.ends_with(&format!(".{d}")))
        })
}

fn checked(raw: &str) -> Result<Url> {
    Url::parse(raw)
        .ok()
        .filter(permitted)
        .ok_or_else(|| "Неизвестный адрес аудиосервера".into())
}

fn choose(items: &[DownloadInfo]) -> Result<&DownloadInfo> {
    items
        .iter()
        .filter(|i| {
            i.preview == Some(false)
                && i.codec
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("mp3"))
                && i.download_info_url.is_some()
        })
        .max_by_key(|i| i.bitrate_in_kbps.unwrap_or(0))
        .ok_or_else(|| {
            if items.iter().any(|i| i.preview == Some(true)) {
                "Только фрагмент".into()
            } else {
                "Нет полного MP3".into()
            }
        })
}

fn valid_mp3(file: &mut File) -> bool {
    fn check(file: &mut File) -> std::io::Result<bool> {
        file.rewind()?;
        let mut header = [0u8; 10];
        file.read_exact(&mut header)?;
        let mut pos = 0;
        if &header[..3] == b"ID3" {
            if header[6..10].iter().any(|&v| v > 127) {
                return Ok(false);
            }
            pos = 10
                + header[6..10]
                    .iter()
                    .fold(0u64, |acc, &v| (acc << 7) | v as u64);
        }
        if file.metadata()?.len() < pos + 100 {
            return Ok(false);
        }
        file.seek(SeekFrom::Start(pos))?;
        let mut data = [0u8; 2048];
        let n = file.read(&mut data)?;
        Ok(data[..n].windows(4).any(|h| {
            h[0] == 255
                && h[1] & 0xe6 == 0xe2
                && h[1] & 0x18 != 0x08
                && h[2] & 0xf0 != 0xf0
                && h[2] & 0x0c != 0x0c
        }))
    }
    check(file).unwrap_or(false)
}

fn exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && File::open(path).is_ok_and(|mut f| valid_mp3(&mut f)) => {
            Ok(true)
        }
        Ok(_) => Err("Имя занято другим файлом".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("Нет доступа к файлу ({e})")),
    }
}

fn disk(e: std::io::Error) -> String {
    format!("Ошибка записи ({e})")
}

async fn save(
    mut response: Response,
    song: &Song,
    path: &Path,
    mut p: Progress,
    tx: &Sender,
    covers: &mut Covers,
) -> Result<State> {
    if response.status() != StatusCode::OK {
        return Err(format!(
            "Сервер аудио вернул HTTP {}",
            response.status().as_u16()
        ));
    }
    p.size = response.content_length();
    tx.send(Event::Progress(p));
    let mut tmp = Builder::new()
        .prefix(".music-")
        .suffix(".part")
        .tempfile_in(path.parent().ok_or("Не выбрана папка")?)
        .map_err(disk)?;
    let start = Instant::now();
    let mut last = start;
    let mut previous = 0;
    while let Some(bytes) = response.chunk().await.map_err(|_| "Соединение прервано")?
    {
        tx.ready().await;
        tmp.write_all(&bytes).map_err(disk)?;
        p.done += bytes.len() as u64;
        let elapsed = last.elapsed().as_secs_f32();
        if elapsed >= 0.08 {
            let recent = (p.done - previous) as f32 / elapsed;
            p.rate = if previous == 0 {
                recent
            } else {
                p.rate * 0.65 + recent * 0.35
            };
            previous = p.done;
            last = Instant::now();
            tx.send(Event::Progress(p));
        }
    }
    if p.size.is_some_and(|len| len != p.done) || !valid_mp3(tmp.as_file_mut()) {
        return Err("Повреждённый или неполный MP3".into());
    }
    p.size = Some(p.done);
    if p.rate == 0.0 {
        p.rate = p.done as f32 / start.elapsed().as_secs_f32().max(0.001);
    }
    tx.send(Event::Progress(p));
    let file = tmp.as_file_mut();
    file.rewind().map_err(disk)?;
    let mut tag = Tag::read_from2(&mut *file).unwrap_or_default();
    tag.set_title(&song.title);
    if !song.artist.is_empty() {
        tag.set_artist(&song.artist);
    }
    if !song.album.is_empty() {
        tag.set_album(&song.album);
    }
    let mut has_cover = tag
        .pictures()
        .any(|p| p.picture_type == PictureType::CoverFront && !p.data.is_empty());
    if !has_cover && let Some(pic) = covers.get(&song.covers, tx).await {
        tag.remove_picture_by_type(PictureType::CoverFront);
        tag.add_frame(pic);
        has_cover = true;
    }
    tx.ready().await;
    file.rewind().map_err(disk)?;
    tag.write_to_file(&mut *file, Version::Id3v24)
        .map_err(|_| "Не удалось сохранить теги MP3")?;
    file.sync_all().map_err(disk)?;
    tmp.persist_noclobber(path).map_err(|e| disk(e.error))?;
    Ok(if has_cover {
        State::Saved
    } else {
        State::WithoutCover
    })
}

struct Downloader {
    api: Client,
    covers: Covers,
    guest: yamuse::Client,
    http: Http,
    challenge: Arc<Mutex<Option<Url>>>,
}

impl Downloader {
    fn new(api: Client, covers: Covers) -> Result<Self> {
        let challenge = Arc::new(Mutex::new(None));
        let pending = challenge.clone();
        let redirects = Policy::custom(move |a| {
            if captcha::is_challenge(a.url()) {
                *pending.lock().unwrap() = Some(a.url().clone());
                return a.stop();
            }
            if a.previous().len() < 5 && permitted(a.url()) {
                a.follow()
            } else {
                a.stop()
            }
        });
        let http = Http::builder()
            .https_only(true)
            .redirect(redirects)
            .referer(false)
            .connect_timeout(Duration::from_secs(12))
            .read_timeout(Duration::from_secs(40))
            .build()
            .map_err(|_| "Не удалось настроить HTTPS")?;
        // Never hand the signed-in transport to the storage or audio servers.
        let guest = yamuse::Client::builder()
            .http_client(http.clone())
            .download_timeout(Duration::from_secs(25))
            .build()
            .map_err(api_error)?;
        Ok(Self {
            api,
            covers,
            guest,
            http,
            challenge,
        })
    }

    async fn one(&mut self, song: &Song, path: &Path, p: Progress, tx: &Sender) -> Result<State> {
        if exists(path)? {
            return Ok(State::Existing);
        }
        let mut retried = false;
        loop {
            let variants = self
                .api
                .track_download_info(&song.id, tx)
                .await
                .map_err(api_error)?;
            let info = choose(&variants)?;
            let xml = checked(info.download_info_url.as_deref().ok_or("Нет ссылки")?)?;
            let url = if info.direct == Some(true) {
                xml
            } else {
                tx.ready().await;
                let result = info.direct_link(self.guest.transport()).await;
                let redirect = self.challenge.lock().unwrap().take();
                if let Some(link) = redirect {
                    tx.wait_for_user(captcha::redirection(&link))
                        .await
                        .map_err(api_error)?;
                    continue;
                }
                checked(&result.map_err(api_error)?)?
            };
            tx.ready().await;
            let response = self.http.get(url).send().await;
            let redirect = self.challenge.lock().unwrap().take();
            if let Some(link) = redirect {
                tx.wait_for_user(captcha::redirection(&link))
                    .await
                    .map_err(api_error)?;
                continue;
            }
            if let Ok(ref r) = response
                && let Some(link) = captcha::detect(r.url(), r.headers(), None, None)
            {
                tx.wait_for_user(link).await.map_err(api_error)?;
                continue;
            }
            if !retried
                && response.as_ref().map_or(true, |r| {
                    r.status() == StatusCode::GONE || r.status().is_server_error()
                })
            {
                retried = true;
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            let mut r = response.map_err(|_| "Нет соединения с сервером аудио")?;
            let kind = r
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            if !r.status().is_success() || kind.contains("html") || kind.contains("json") {
                let mut bytes = Vec::new();
                while let Ok(Some(chunk)) = r.chunk().await {
                    bytes.extend_from_slice(&chunk);
                    if bytes.len() > 128 * 1024 {
                        break;
                    }
                }
                let json = serde_json::from_slice(&bytes).ok();
                if let Some(link) = captcha::detect(
                    r.url(),
                    r.headers(),
                    json.as_ref(),
                    Some(&String::from_utf8_lossy(&bytes)),
                ) {
                    tx.wait_for_user(link).await.map_err(api_error)?;
                    continue;
                }
                return Err(format!("Нет аудио (HTTP {})", r.status().as_u16()));
            }
            return save(r, song, path, p, tx, &mut self.covers).await;
        }
    }
}

trait Worker: Send + 'static {
    fn transfer(
        &mut self,
        song: &Song,
        path: &Path,
        p: Progress,
        tx: &Sender,
    ) -> impl Future<Output = Result<State>> + Send;
}
impl Worker for Downloader {
    async fn transfer(
        &mut self,
        song: &Song,
        path: &Path,
        p: Progress,
        tx: &Sender,
    ) -> Result<State> {
        self.one(song, path, p, tx).await
    }
}

async fn run_workers(
    workers: Vec<impl Worker>,
    tracks: Vec<(usize, Song)>,
    folder: &Path,
    tx: &Sender,
) -> Result<()> {
    let queue = Arc::new(Mutex::new(tracks.into_iter()));
    // Dropping the JoinSet cancels every in-flight transfer and drops its temp file.
    let mut tasks = tokio::task::JoinSet::new();
    for (i, mut worker) in workers.into_iter().enumerate() {
        let folder = folder.to_owned();
        let tx = tx.clone();
        let queue = queue.clone();
        tasks.spawn(async move {
            if i > 0 {
                tokio::time::sleep(Duration::from_millis(i as u64 * 65)).await;
            }
            loop {
                tx.ready().await;
                let next = queue.lock().unwrap().next();
                let Some((row, song)) = next else {
                    break;
                };
                let p = Progress {
                    row,
                    ..Default::default()
                };
                tx.send(Event::Progress(p));
                let path = folder.join(filename(&song));
                let state = worker
                    .transfer(&song, &path, p, &tx)
                    .await
                    .unwrap_or_else(State::Failed);
                let existing = state == State::Existing;
                tx.send(Event::Track(row, state));
                if !existing && queue.lock().unwrap().len() > 0 {
                    tokio::time::sleep(Duration::from_millis(180)).await;
                }
            }
        });
    }
    while let Some(task) = tasks.join_next().await {
        task.map_err(|_| "Загрузка прервана")?;
    }
    Ok(())
}

pub async fn run(
    api: Client,
    tracks: Vec<(usize, Song)>,
    folder: &Path,
    parallel: usize,
    tx: &Sender,
) -> Result<()> {
    fs::create_dir_all(folder).map_err(disk)?;
    let count = parallel
        .clamp(1, crate::settings::MAX_PARALLEL)
        .min(tracks.len());
    let covers = Covers::new()?;
    let workers = (0..count)
        .map(|_| Downloader::new(api.clone(), covers.clone()))
        .collect::<Result<Vec<_>>>()?;
    run_workers(workers, tracks, folder, tx).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, sync::mpsc, thread};
    fn fixture() -> Song {
        Song::from_track("123".into(), None)
    }
    struct LocalWorker {
        frames: usize,
        covers: Covers,
    }
    impl Worker for LocalWorker {
        async fn transfer(
            &mut self,
            song: &Song,
            path: &Path,
            p: Progress,
            tx: &Sender,
        ) -> Result<State> {
            let response = serve(self.frames, self.frames).await;
            save(response, song, path, p, tx, &mut self.covers).await
        }
    }
    fn local_queue() -> Vec<(usize, Song)> {
        (0..6)
            .map(|row| {
                let mut song = Song::from_track(row.to_string(), None);
                song.covers.push("fixture".into());
                (row, song)
            })
            .collect()
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn three_parallel_workers_process_six_distinct_files() {
        let root = tempfile::tempdir().unwrap();
        let (sender, rx) = mpsc::channel();
        let tx = Sender::new(sender, Default::default());
        let covers = Covers::fixture();
        let workers = (0..3)
            .map(|_| LocalWorker {
                frames: 100,
                covers: covers.clone(),
            })
            .collect();
        run_workers(workers, local_queue(), root.path(), &tx)
            .await
            .unwrap();
        let mut batch = Batch::new(6);
        let mut peak = 0;
        let mut previous = 0.;
        let mut finished = std::collections::HashSet::new();
        for event in rx.try_iter() {
            match event {
                Event::Progress(p) => batch.update(p),
                Event::Track(row, state) => {
                    assert_eq!(state, State::Saved);
                    assert!(finished.insert(row));
                    batch.finish(row);
                }
                _ => panic!("unexpected event"),
            }
            peak = peak.max(batch.active.len());
            assert!(batch.total_fraction() >= previous);
            previous = batch.total_fraction();
        }
        assert_eq!(peak, 3);
        assert_eq!(batch.complete, 6);
        assert_eq!(batch.total_fraction(), 1.);
        assert_eq!(root.path().read_dir().unwrap().count(), 6);
        for (_, song) in local_queue() {
            let tag = Tag::read_from_path(root.path().join(filename(&song))).unwrap();
            assert_eq!(tag.title(), Some(song.title.as_str()));
            assert_eq!(tag.pictures().count(), 1);
        }
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn cancelling_parallel_jobs_removes_all_partial_files() {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().to_owned();
        let tx = Sender::new(mpsc::channel().0, Default::default());
        let workers = (0..3)
            .map(|_| LocalWorker {
                frames: 1000,
                covers: Covers::fixture(),
            })
            .collect();
        let job =
            tokio::spawn(async move { run_workers(workers, local_queue(), &output, &tx).await });
        let wait_for_files = |n| {
            let path = root.path();
            async move {
                tokio::time::timeout(Duration::from_secs(3), async move {
                    while path.read_dir().unwrap().count() != n {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                })
                .await
                .unwrap();
            }
        };
        wait_for_files(3).await;
        job.abort();
        assert!(job.await.unwrap_err().is_cancelled());
        wait_for_files(0).await;
    }
    #[test]
    fn parallel_progress_stays_monotonic_when_files_finish_out_of_order() {
        let mut b = Batch::new(4);
        b.update(Progress {
            row: 7,
            done: 50,
            size: Some(100),
            rate: 500.,
        });
        b.update(Progress {
            row: 4,
            done: 20,
            size: Some(40),
            rate: 300.,
        });
        b.update(Progress {
            row: 6,
            ..Default::default()
        });
        assert_eq!(b.total_fraction(), 0.25);
        assert_eq!(b.speed(), 800.);
        b.finish(4);
        assert_eq!(b.overall_text(), "Всего  37,5%");
        b.finish(6);
        assert_eq!(b.total_fraction(), 0.625);
        b.finish(7);
        assert_eq!(b.total_fraction(), 0.75);
        b.update(Progress {
            row: 5,
            size: Some(120),
            done: 120,
            ..Default::default()
        });
        assert!(b.total_fraction() < 1.);
        b.finish(5);
        assert_eq!(b.overall_text(), "Всего  100%");
        assert_eq!(Batch::new(0).total_fraction(), 0.);
    }

    async fn assert_art_in_mp3(song: &Song, covers: &mut Covers, tx: &Sender) {
        let art = covers.get(&song.covers, tx).await.expect("Нет обложки");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("art.mp3");
        let result = save(
            serve(20, 20).await,
            song,
            &path,
            Progress::default(),
            tx,
            covers,
        )
        .await
        .unwrap();
        assert_eq!(result, State::Saved);
        assert!(exists(&path).unwrap());
        let tag = Tag::read_from_path(&path).unwrap();
        let frames = tag.pictures().collect::<Vec<_>>();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].picture_type, PictureType::CoverFront);
        assert_eq!(frames[0].mime_type, art.mime_type);
        assert_eq!(frames[0].data, art.data);
        let img = image::load_from_memory(&frames[0].data).unwrap();
        assert!(img.width() >= 32 && img.height() >= 32);
        assert_eq!(tag.title(), Some(song.title.as_str()));
        let file = std::fs::read(path).unwrap();
        let mut silence = [0u8; 417];
        silence[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x64]);
        assert!(file.ends_with(&silence.repeat(20)));
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[tokio::test]
    async fn embeds_cover_and_preserves_audio() {
        let mut song = fixture();
        song.covers.push("fixture".into());
        let tx = Sender::new(mpsc::channel().0, Default::default());
        let mut cache = Covers::fixture();
        assert_art_in_mp3(&song, &mut cache, &tx).await;
    }

    #[tokio::test]
    #[ignore = "Проверяет публичную обложку Яндекса без входа"]
    async fn public_cover_to_synthetic_mp3() {
        let response = Http::builder()
            .https_only(true)
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap()
            .get("https://api.music.yandex.net/tracks/10994777")
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        let mut metadata: serde_json::Value = response.json().await.unwrap();
        let track = yamuse::tolerant::deserialize_lossy(metadata["result"][0].take()).unwrap();
        let song = Song::from_track("10994777".into(), Some(&track));
        assert!(!song.covers.is_empty());
        let tx = Sender::new(mpsc::channel().0, Default::default());
        let mut cache = Covers::new().unwrap();
        assert_art_in_mp3(&song, &mut cache, &tx).await;
    }
    #[test]
    fn selects_full_best_mp3() {
        let data: Vec<DownloadInfo> = serde_json::from_str(
            r#"[
            {"preview":true,"codec":"mp3","bitrateInKbps":320,"downloadInfoUrl":"a"},
            {"codec":"mp3","bitrateInKbps":320,"downloadInfoUrl":"b"},
            {"preview":false,"codec":"mp3","bitrateInKbps":128,"downloadInfoUrl":"c"},
            {"preview":false,"codec":"mp3","bitrateInKbps":192,"downloadInfoUrl":"d"}
        ]"#,
        )
        .unwrap();
        assert!(choose(&data[..2]).is_err());
        assert_eq!(choose(&data).unwrap().bitrate_in_kbps, Some(192));
    }
    #[test]
    fn storage_urls_and_paths() {
        for u in [
            "http://storage.mds.yandex.net",
            "https://yandex.ru.evil.org",
            "https://user@yandex.net",
            "https://192.168.1.1",
            "https://notyandex.ru",
        ] {
            assert!(checked(u).is_err());
        }
        assert!(checked("https://storage.mds.yandex.net/download-info/1").is_ok());
        let mut song = fixture();
        song.label = "CON. /\\:*?|Тест\"".into();
        let name = filename(&song);
        assert!(name.starts_with("_CON."));
        assert_eq!(Path::new(&name).components().count(), 1);
        assert!(name.ends_with("[123].mp3"));
        song.label = "🎸".repeat(300);
        assert!(filename(&song).encode_utf16().count() < 160);
    }

    async fn serve(n: usize, advertised: usize) -> Response {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = socket.read(&mut request).unwrap();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                advertised * 417
            )
            .unwrap();
            let mut silence = [0u8; 417];
            silence[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x64]);
            for i in 0..n {
                if socket.write_all(&silence).is_err() {
                    break;
                }
                if i % 10 == 0 {
                    thread::sleep(Duration::from_millis(50));
                }
            }
        });
        Http::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("http://{address}"))
            .send()
            .await
            .unwrap()
    }
    #[tokio::test]
    async fn streamed_file_progress_and_tags() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.mp3");
        let (sender, rx) = mpsc::channel();
        let tx = Sender::new(sender, Default::default());
        let song = fixture();
        let res = save(
            serve(80, 80).await,
            &song,
            &path,
            Progress::default(),
            &tx,
            &mut Covers::new().unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(res, State::WithoutCover);
        assert!(exists(&path).unwrap());
        assert_eq!(
            Tag::read_from_path(&path).unwrap().title(),
            Some("Трек 123")
        );
        let events = rx
            .try_iter()
            .filter_map(|e| {
                if let Event::Progress(p) = e {
                    Some(p)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert!(
            events
                .iter()
                .any(|p| p.rate > 0.0 && p.done > 0 && p.done < 80 * 417)
        );
        assert_eq!(events.last().unwrap().fraction(), Some(1.0));
        assert!(events.windows(2).all(|p| p[0].done <= p[1].done));
    }
    #[tokio::test]
    async fn cancelled_and_incomplete_transfers_leave_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.mp3");
        let tx = Sender::new(mpsc::channel().0, Default::default());
        let song = fixture();
        let mut covers = Covers::new().unwrap();
        let incomplete = save(
            serve(5, 90).await,
            &song,
            &path,
            Progress::default(),
            &tx,
            &mut covers,
        )
        .await;
        assert!(incomplete.is_err());
        assert!(!path.exists());
        let future = save(
            serve(100, 100).await,
            &song,
            &path,
            Progress::default(),
            &tx,
            &mut covers,
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(90), future)
                .await
                .is_err()
        );
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }
}
