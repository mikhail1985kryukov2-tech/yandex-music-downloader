use crate::Client;
use crate::{Event, Result, Sender};
use reqwest::Url;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use yamuse::{
    DeviceAuthOptions, Error,
    models::{Playlist, Track, TrackShort},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Likes,
    List(String, i64),
    Uuid(String),
    Tracks(Vec<String>),
}

#[derive(Clone, Debug)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub covers: Vec<String>,
    pub ms: u64,
    pub label: String,
    pub filter: String,
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Song {
    pub fn from_track(id: String, track: Option<&Track>) -> Self {
        let mut title = track
            .and_then(|t| t.title.as_deref())
            .map(clean)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Трек {id}"));
        if let Some(version) = track
            .and_then(|t| t.version.as_deref())
            .filter(|v| !v.is_empty())
        {
            title.push_str(&format!(" ({})", clean(version)));
        }
        let artist = track.map(|t| clean(&t.artists_name())).unwrap_or_default();
        let album = track
            .and_then(Track::album)
            .and_then(|a| a.title.as_deref())
            .map(clean)
            .unwrap_or_default();
        let ms = track.and_then(|t| t.duration_ms).unwrap_or(0).max(0) as u64;
        let covers = track.map(crate::covers::urls).unwrap_or_default();
        let label = if artist.is_empty() {
            title.clone()
        } else {
            format!("{artist} — {title}")
        };
        let filter = format!("{label} {album} {id}").to_lowercase();
        Self {
            id,
            title,
            artist,
            album,
            covers,
            ms,
            label,
            filter,
        }
    }
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit())
}

fn key(s: &str) -> bool {
    !s.is_empty()
        && s.len() < 100
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && s != "."
        && s != ".."
}

fn parse_one(s: &str) -> Option<Source> {
    if digits(s) {
        return Some(Source::Tracks(vec![s.into()]));
    }
    let url = Url::parse(s).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !matches!(
            url.host_str()?,
            "music.yandex.ru"
                | "music.yandex.by"
                | "music.yandex.kz"
                | "music.yandex.com"
                | "music.yandex.uz"
                | "music.yandex.ua"
                | "music.yandex.com.tr"
                | "music.yandex.az"
                | "music.yandex.am"
                | "music.yandex.co.il"
        )
    {
        return None;
    }
    let parts: Vec<_> = url.path().trim_matches('/').split('/').collect();
    match parts.as_slice() {
        ["track", id] | ["album", _, "track", id] if digits(id) => {
            Some(Source::Tracks(vec![id.to_string()]))
        }
        ["playlist" | "playlists", id] if key(id) => Some(Source::Uuid(id.to_string())),
        ["users", owner, "playlists", kind] if key(owner) && digits(kind) => {
            Some(Source::List(owner.to_string(), kind.parse().ok()?))
        }
        ["collection", "tracks"] => Some(Source::Likes),
        _ => None,
    }
}

pub fn parse_input(input: &str) -> Result<Source> {
    let vals: Vec<_> = input
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();
    let mut ids = Vec::new();
    for val in &vals {
        match parse_one(val) {
            Some(Source::Tracks(mut tracks)) => ids.append(&mut tracks),
            Some(other) if vals.len() == 1 => return Ok(other),
            _ => return Err("Нужна ссылка на плейлист или ссылки на треки".into()),
        }
    }
    if ids.is_empty() {
        return Err("Введите ссылку или номер трека".into());
    }
    Ok(Source::Tracks(ids))
}

pub fn api_error(e: Error) -> String {
    match e {
        Error::Unauthorized(_) => "Нет доступа. Проверьте вход и подписку".into(),
        Error::NotFound(_) => "Не найдено в Яндекс Музыке".into(),
        Error::Network(_) | Error::TimedOut => "Ошибка сети. Повторите попытку".into(),
        Error::RateLimited { .. } => "Лимит запросов. Повторите позже".into(),
        Error::DeviceAuth(_) => "Вход не подтверждён или код устарел".into(),
        Error::BadRequest(_) => "Яндекс отклонил запрос".into(),
        Error::Http { status, .. } => format!("Яндекс вернул HTTP {status}"),
        _ => "Неожиданный ответ Яндекса".into(),
    }
}

pub fn client(token: Option<String>) -> Result<Client> {
    Client::new(token).map_err(api_error)
}

fn verification_site(url: Option<&str>) -> &'static str {
    match url.map(|s| s.trim_end_matches('/')) {
        Some("https://ya.ru/device") => "ya.ru/device",
        Some("https://oauth.yandex.com/device") => "oauth.yandex.com/device",
        _ => "oauth.yandex.ru/device",
    }
}

pub async fn login(token: Option<String>, tx: &Sender) -> Result<Client> {
    let token = if let Some(token) = token {
        token
    } else {
        let options = DeviceAuthOptions {
            device_name: crate::APP_NAME.into(),
            ..Default::default()
        };
        let guest = client(None)?;
        let code = guest
            .request_device_code(&options, tx)
            .await
            .map_err(api_error)?;
        let secret = code.device_code.ok_or("Код входа не получен")?;
        let visible = code
            .user_code
            .filter(|s| key(s))
            .ok_or("Код входа не получен")?;
        tx.send(Event::Code(
            visible,
            verification_site(code.verification_url.as_deref()),
        ));
        let delay = Duration::from_secs(code.interval.unwrap_or(5).clamp(3, 60));
        let deadline = tokio::time::Instant::now()
            + Duration::from_secs(code.expires_in.unwrap_or(300).min(900));
        loop {
            tokio::time::sleep(delay).await;
            if tokio::time::Instant::now() >= deadline {
                return Err("Код устарел. Войдите заново".into());
            }
            match guest.poll_device_token(&secret, &options, tx).await {
                Ok(Some(token)) => break token.access_token.ok_or("Не удалось войти")?,
                Ok(None) | Err(Error::Network(_) | Error::TimedOut) => {}
                Err(e) => return Err(api_error(e)),
            }
        }
    };
    let mut api = client(Some(token))?;
    api.init(tx).await.map_err(api_error)?;
    if api.uid <= 0 {
        return Err("Проверьте доступ к Яндекс Музыке".into());
    }
    Ok(api)
}

pub async fn sources(api: &Client, tx: &Sender) {
    let own = api.user_playlists_list(tx).await;
    let liked = api.liked_playlists(tx).await;
    let mut seen = HashSet::new();
    let mut choices = vec![(Source::Likes, "Мне нравится".to_string())];
    let warning = own.is_err() || liked.is_err();
    for pl in own.unwrap_or_default().into_iter().chain(
        liked
            .unwrap_or_default()
            .into_iter()
            .filter_map(|l| l.playlist),
    ) {
        let uid = pl.uid.or_else(|| pl.owner.as_ref()?.uid);
        let source = match (uid, pl.kind, pl.playlist_uuid) {
            (Some(owner), Some(kind), _) => Source::List(owner.to_string(), kind),
            (_, _, Some(uuid)) if key(&uuid) => Source::Uuid(uuid),
            _ => continue,
        };
        if seen.insert(source.clone()) {
            choices.push((source, clean(pl.title.as_deref().unwrap_or("Плейлист"))));
        }
    }
    tx.send(Event::Choices(choices, warning));
}

fn id_of(row: &TrackShort) -> Option<String> {
    let id = row
        .id
        .as_ref()
        .or_else(|| row.track.as_ref()?.id.as_ref())?
        .to_string();
    let base = id.split(':').next()?;
    key(base).then(|| base.to_string())
}

fn merge_tracks(ids: &[String], tracks: Vec<Track>, map: &mut HashMap<String, Song>) {
    for t in tracks {
        for alias in [t.id.as_ref(), t.real_id.as_ref()].into_iter().flatten() {
            let full = alias.to_string();
            let id = full.split(':').next().unwrap_or("");
            if ids.iter().any(|k| k == id) {
                map.entry(id.into())
                    .or_insert_with(|| Song::from_track(id.into(), Some(&t)));
            }
        }
    }
}

async fn playlist(api: &Client, source: &Source, tx: &Sender) -> Result<Playlist> {
    let path = match source {
        Source::List(owner, kind) if key(owner) => format!("/users/{owner}/playlists/{kind}"),
        Source::Uuid(uuid) if key(uuid) => format!("/playlist/{uuid}"),
        _ => return Err("Неверная ссылка".into()),
    };
    api.playlist(&path, tx).await.map_err(api_error)
}

pub async fn load(api: &Client, source: &Source, tx: &Sender) -> Result<()> {
    let (name, rows, expected) = match source {
        Source::Likes => (
            "Мне нравится".into(),
            api.liked_tracks(tx).await.map_err(api_error)?.tracks,
            None,
        ),
        Source::Tracks(_) => ("По ссылке".into(), vec![], None),
        _ => {
            let p = playlist(api, source, tx).await?;
            (
                clean(p.title.as_deref().unwrap_or("Плейлист")),
                p.tracks,
                p.track_count,
            )
        }
    };
    let mut by_id = HashMap::new();
    let mut ids = Vec::new();
    let mut missing = expected
        .unwrap_or_default()
        .saturating_sub(rows.len() as i64)
        .max(0) as usize;
    for row in rows {
        let Some(id) = id_of(&row) else {
            missing += 1;
            continue;
        };
        if let Some(track) = row.track.filter(|t| t.title.is_some()) {
            by_id.insert(id.clone(), Song::from_track(id.clone(), Some(&track)));
        }
        ids.push(id);
    }
    if let Source::Tracks(v) = source {
        ids.clone_from(v);
    }
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    let need = ids
        .iter()
        .filter(|id| !by_id.contains_key(*id))
        .cloned()
        .collect::<Vec<_>>();
    for chunk in need.chunks(100) {
        tx.send(Event::Reading(by_id.len(), ids.len()));
        let mut result = api.tracks(chunk, tx).await;
        if result.as_ref().is_err_and(Error::is_retryable) {
            tokio::time::sleep(Duration::from_secs(2)).await;
            result = api.tracks(chunk, tx).await;
        }
        match result {
            Ok(tracks) => merge_tracks(chunk, tracks, &mut by_id),
            Err(Error::NotFound(_) | Error::BadRequest(_)) => {}
            Err(e) => return Err(api_error(e)),
        }
    }
    let songs = ids
        .into_iter()
        .map(|id| {
            by_id
                .remove(&id)
                .unwrap_or_else(|| Song::from_track(id, None))
        })
        .collect();
    tx.send(Event::Songs(source.clone(), name, songs, missing));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn track_list_and_playlist() {
        assert_eq!(
            parse_input("https://music.yandex.ru/album/512/track/32?utm_medium=copy_link, 13")
                .unwrap(),
            Source::Tracks(vec!["32".into(), "13".into()])
        );
        assert_eq!(
            parse_input("https://music.yandex.ru/playlists/ab-d1?x=3").unwrap(),
            Source::Uuid("ab-d1".into())
        );
        assert_eq!(
            parse_input("https://music.yandex.ru/users/test/playlists/42").unwrap(),
            Source::List("test".into(), 42)
        );
        for s in [
            "https://music.yandex.ru.example.org/track/1",
            "https://example.com/album/3/track/9",
            "2 https://music.yandex.ru/playlists/55",
            "file:///etc/hosts",
            "",
        ] {
            assert!(parse_input(s).is_err());
        }
    }
    #[test]
    fn metadata_uses_ids_not_response_order() {
        let ids = ["10".into(), "11".into()];
        let tracks: Vec<Track> = serde_json::from_str(
            r#"[{"id":"11:2","title":"Б","artists":[{"name":"Тест"}]},{"id":10,"title":"А"}]"#,
        )
        .unwrap();
        let mut map = HashMap::new();
        merge_tracks(&ids, tracks, &mut map);
        assert_eq!(map["10"].label, "А");
        assert_eq!(map["11"].label, "Тест — Б");
    }
}

#[cfg(test)]
mod online_tests {
    use super::*;
    #[tokio::test]
    #[ignore = "Сетевой тест без авторизации"]
    async fn anonymous_api() {
        let api = client(None).unwrap();
        let tx = &Sender::new(std::sync::mpsc::channel().0, Default::default());
        let variants = api
            .track_download_info("10994777", tx)
            .await
            .map_err(api_error)
            .unwrap();
        assert!(
            variants
                .iter()
                .any(|v| v.preview == Some(true) && v.codec.as_deref() == Some("mp3"))
        );
    }

    #[tokio::test]
    #[ignore = "Создаёт временный код устройства без показа и подтверждения"]
    async fn device_code_before_approval() {
        let api = client(None).unwrap();
        let tx = &Sender::new(std::sync::mpsc::channel().0, Default::default());
        let options = DeviceAuthOptions {
            device_name: crate::APP_NAME.into(),
            ..Default::default()
        };
        let code = api
            .request_device_code(&options, tx)
            .await
            .map_err(api_error)
            .unwrap();
        assert!(code.user_code.as_deref().is_some_and(key));
        let url = code
            .verification_url
            .as_deref()
            .and_then(|u| Url::parse(u).ok())
            .unwrap();
        assert_eq!(url.scheme(), "https");
        assert_eq!(
            format!("https://{}", verification_site(Some(url.as_str()))),
            url.as_str().trim_end_matches('/')
        );
        tokio::time::sleep(Duration::from_secs(code.interval.unwrap_or(5).max(3))).await;
        assert!(
            api.poll_device_token(&code.device_code.unwrap(), &options, tx)
                .await
                .map_err(api_error)
                .unwrap()
                .is_none()
        );
    }
}
