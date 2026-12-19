use crate::{Sender, captcha};
use id3::frame::{Picture, PictureType};
use image::{ImageFormat, ImageReader};
use reqwest::{Client, Url, redirect::Policy};
use std::{collections::VecDeque, io::Cursor, time::Duration};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, Mutex},
};
use yamuse::models::Track;

const MAX_BYTES: usize = 4 * 1024 * 1024;
const CACHE_BYTES: usize = 12 * 1024 * 1024;

fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some(
                "avatars.yandex.net"
                    | "avatars.mds.yandex.net"
                    | "avatars.yandex.ru"
                    | "avatars.mds.yandex.ru"
                    | "avatars.dzeninfra.ru"
            )
        )
}

pub fn urls(t: &Track) -> Vec<String> {
    let mut res = vec![];
    let art = t.cover_uri.as_deref();
    let album = t.album();
    let fields = [
        art,
        album.and_then(|a| a.cover_uri.as_deref()),
        album.and_then(|a| a.cover.as_ref()?.uri.as_deref()),
    ];
    for size in ["600x600", "400x400"] {
        for uri in fields.into_iter().flatten().filter(|s| !s.is_empty()) {
            let link = yamuse::models::normalize_image_url(uri.trim(), size);
            let link = if let Some(rest) = link.strip_prefix("http://") {
                format!("https://{rest}")
            } else {
                link
            };
            if !res.contains(&link) && Url::parse(&link).is_ok_and(|u| allowed(&u)) {
                res.push(link);
            }
        }
        if res.len() >= 4 {
            break;
        }
    }
    res.truncate(4);
    res
}

fn picture(bytes: Vec<u8>) -> Option<Picture> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return None;
    }
    let format = image::guess_format(&bytes).ok()?;
    let mime = match format {
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Png => "image/png",
        _ => return None,
    };
    // Validate the image with bounded memory. The tag gets the original bytes.
    let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    if decoded.width() < 32 || decoded.height() < 32 {
        return None;
    }
    Some(Picture {
        mime_type: mime.into(),
        picture_type: PictureType::CoverFront,
        description: String::new(),
        data: bytes,
    })
}

#[derive(Clone)]
pub struct Covers {
    http: Client,
    cache: Arc<Mutex<Cache>>,
    slots: Arc<Vec<tokio::sync::Mutex<()>>>,
}

#[derive(Default)]
struct Cache {
    entries: VecDeque<(String, Picture)>,
    bytes: usize,
}

impl Covers {
    #[cfg(test)]
    pub fn fixture() -> Self {
        let instance = Self::new().unwrap();
        let mut cache = instance.cache.lock().unwrap();
        let mut bytes = Cursor::new(Vec::new());
        image::RgbaImage::from_raw(64, 64, crate::icon::rgba(64))
            .unwrap()
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        let art = picture(bytes.into_inner()).unwrap();
        cache.bytes = art.data.len();
        cache.entries.push_back(("fixture".into(), art));
        drop(cache);
        instance
    }
    pub fn new() -> crate::Result<Self> {
        // This client never receives an account token.
        let http = Client::builder()
            .https_only(true)
            .referer(false)
            .redirect(Policy::custom(|a| {
                if a.previous().len() < 3 && allowed(a.url()) && !captcha::is_challenge(a.url()) {
                    a.follow()
                } else {
                    a.stop()
                }
            }))
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| "Не удалось настроить загрузку обложек")?;
        Ok(Self {
            http,
            cache: Default::default(),
            slots: Arc::new((0..32).map(|_| tokio::sync::Mutex::new(())).collect()),
        })
    }

    async fn fetch(&self, url: &str, tx: &Sender) -> Option<Picture> {
        let url = Url::parse(url).ok().filter(allowed)?;
        loop {
            tx.ready().await;
            let mut response = self
                .http
                .get(url.clone())
                .header("Accept", "image/jpeg, image/png")
                .send()
                .await
                .ok()?;
            if let Some(link) = captcha::detect(response.url(), response.headers(), None, None) {
                drop(response);
                tx.wait_for_user(link).await.ok()?;
                continue;
            }
            if response
                .content_length()
                .is_some_and(|len| len > MAX_BYTES as u64)
            {
                return None;
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.ok()? {
                if bytes.len() + chunk.len() > MAX_BYTES {
                    return None;
                }
                bytes.extend_from_slice(&chunk);
            }
            if !response.status().is_success() || image::guess_format(&bytes).is_err() {
                let json = serde_json::from_slice(&bytes).ok();
                let html = String::from_utf8_lossy(&bytes[..bytes.len().min(128 * 1024)]);
                if let Some(link) = captcha::detect(
                    response.url(),
                    response.headers(),
                    json.as_ref(),
                    Some(&html),
                ) {
                    tx.wait_for_user(link).await.ok()?;
                    continue;
                }
                return None;
            }
            return picture(bytes);
        }
    }

    pub async fn get(&self, links: &[String], tx: &Sender) -> Option<Picture> {
        // Only one worker fetches an album cover. Other albums may load in parallel.
        let mut key = DefaultHasher::new();
        links.first()?.hash(&mut key);
        let _slot = self.slots[key.finish() as usize % self.slots.len()]
            .lock()
            .await;
        {
            let cache = self.cache.lock().unwrap();
            for link in links {
                if let Some((_, pic)) = cache.entries.iter().find(|(k, _)| k == link) {
                    return Some(pic.clone());
                }
            }
        }
        for link in links {
            if let Some(pic) = self.fetch(link, tx).await {
                let mut cache = self.cache.lock().unwrap();
                cache.bytes += pic.data.len();
                while cache.bytes > CACHE_BYTES || cache.entries.len() >= 24 {
                    if let Some((_, old)) = cache.entries.pop_front() {
                        cache.bytes -= old.data.len();
                    } else {
                        break;
                    }
                }
                cache.entries.push_back((link.clone(), pic.clone()));
                return Some(pic);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn covers_are_deduplicated_and_use_album_fallback() {
        let t:Track=serde_json::from_str(r#"{"coverUri":"https://unrelated.example/%%","albums":[{"coverUri":"avatars.yandex.net/get-music-content/123/abc/%%"}]}"#).unwrap();
        assert_eq!(
            urls(&t),
            [
                "https://avatars.yandex.net/get-music-content/123/abc/600x600",
                "https://avatars.yandex.net/get-music-content/123/abc/400x400"
            ]
        );
        let t:Track=serde_json::from_str(r#"{"coverUri":"//avatars.yandex.net/a/%%","albums":[{"coverUri":"avatars.yandex.net/a/%%"}]}"#).unwrap();
        assert_eq!(urls(&t).len(), 2);
        assert!(urls(&Track::default()).is_empty());
        assert!(!allowed(
            &Url::parse("https://avatars.yandex.net.bad.example/test").unwrap()
        ));
    }
    #[test]
    fn rejects_truncated_images_and_html() {
        assert!(picture(b"<html>not an image</html>".to_vec()).is_none());
        assert!(picture(b"\x89PNG\r\n\x1a\n".to_vec()).is_none());
        assert!(picture(b"\xff\xd8\xff\xe0".to_vec()).is_none());
    }
}
