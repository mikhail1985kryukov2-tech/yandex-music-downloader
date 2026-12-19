use crate::{Sender, captcha};
use reqwest::{
    Client as Http, RequestBuilder,
    header::{AUTHORIZATION, HeaderValue},
    redirect::Policy,
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::time::Duration;
use yamuse::{
    DeviceAuthOptions, Error, Result,
    models::{DeviceCode, DownloadInfo, Like, OAuthToken, Playlist, Status, Track, TracksList},
    tolerant::deserialize_lossy,
};

#[derive(Clone)]
pub struct Client {
    http: Http,
    auth: Option<HeaderValue>,
    pub uid: i64,
}

fn invalid() -> Error {
    Error::InvalidResponse(String::new())
}

// Keep original headers and error envelopes until we've checked for an
// interactive verification. Do not copy raw replies to the UI or a log.
async fn request(req: RequestBuilder, tx: &Sender) -> Result<Value> {
    let mut retries = 0;
    loop {
        tx.api_ready().await;
        let resp = match req.try_clone().ok_or_else(invalid)?.send().await {
            Err(_) if retries == 0 => {
                retries += 1;
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            Err(_) => return Err(Error::Network(String::new())),
            Ok(r) => r,
        };
        let status = resp.status();
        let base = resp.url().clone();
        let headers = resp.headers().clone();
        if let Some(link) = captcha::detect(&base, &headers, None, None) {
            drop(resp);
            tx.wait_for_user(link).await?;
            continue;
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|_| Error::Network(String::new()))?;
        let json = serde_json::from_slice::<Value>(&bytes).ok();
        let html = json
            .is_none()
            .then(|| String::from_utf8_lossy(&bytes[..bytes.len().min(128 * 1024)]));
        if let Some(link) = captcha::detect(&base, &headers, json.as_ref(), html.as_deref()) {
            tx.wait_for_user(link).await?;
            continue;
        }
        if status.is_success() {
            let mut value = json.ok_or_else(invalid)?;
            if let Some(result) = value.get_mut("result") {
                return Ok(result.take());
            }
            if value.get("error").is_some() {
                return Err(invalid());
            }
            return Ok(value);
        }
        if status.as_u16() == 429 {
            let wait = headers
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(15);
            tx.defer_api(wait);
            if retries == 0 {
                retries += 1;
                continue;
            }
        }
        if status.is_server_error() && retries == 0 {
            retries += 1;
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        }
        return Err(match status.as_u16() {
            400 if json
                .as_ref()
                .and_then(|v| v.get("error"))
                .and_then(Value::as_str)
                == Some("authorization_pending") =>
            {
                Error::BadRequest("pending".into())
            }
            400 => Error::BadRequest(String::new()),
            401 | 403 => Error::Unauthorized(String::new()),
            404 => Error::NotFound(String::new()),
            429 => Error::RateLimited {
                message: String::new(),
                retry_after: None,
            },
            status => Error::Http {
                status,
                message: String::new(),
            },
        });
    }
}

impl Client {
    pub fn new(token: Option<String>) -> Result<Self> {
        let http = Http::builder()
            .https_only(true)
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(40))
            .user_agent(concat!("YandexMusicDownloader/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| invalid())?;
        let auth = token
            .map(|t| {
                let mut h = HeaderValue::from_str(&format!("OAuth {t}")).map_err(|_| invalid())?;
                h.set_sensitive(true);
                Ok::<_, Error>(h)
            })
            .transpose()?;
        Ok(Self { http, auth, uid: 0 })
    }

    pub async fn request_device_code(
        &self,
        o: &DeviceAuthOptions,
        tx: &Sender,
    ) -> Result<DeviceCode> {
        let id = format!("{:032x}", rand::random::<u128>());
        let req = self
            .http
            .post("https://oauth.yandex.ru/device/code")
            .form(&[
                ("client_id", &o.client_id),
                ("device_id", &id),
                ("device_name", &o.device_name),
            ]);
        serde_json::from_value(request(req, tx).await?).map_err(|_| invalid())
    }

    pub async fn poll_device_token(
        &self,
        secret: &str,
        o: &DeviceAuthOptions,
        tx: &Sender,
    ) -> Result<Option<OAuthToken>> {
        let req = self.http.post("https://oauth.yandex.ru/token").form(&[
            ("grant_type", "device_code"),
            ("code", secret),
            ("client_id", o.client_id.as_str()),
            ("client_secret", o.client_secret.as_str()),
        ]);
        match request(req, tx).await {
            Ok(v) => serde_json::from_value(v).map(Some).map_err(|_| invalid()),
            Err(Error::BadRequest(s)) if s == "pending" => Ok(None),
            Err(Error::BadRequest(_)) => Err(Error::DeviceAuth("rejected".into())),
            Err(e) => Err(e),
        }
    }

    fn music(&self, path: &str, post: bool) -> RequestBuilder {
        let url = format!("{}{path}", yamuse::DEFAULT_BASE_URL);
        let req = if post {
            self.http.post(url)
        } else {
            self.http.get(url)
        };
        let req = req
            .header("X-Yandex-Music-Client", yamuse::transport::CLIENT_HEADER)
            .header("Accept-Language", "ru");
        if let Some(token) = self.auth.as_ref() {
            req.header(AUTHORIZATION, token.clone())
        } else {
            req
        }
    }

    async fn get<T: DeserializeOwned>(&self, path: &str, tx: &Sender) -> Result<T> {
        deserialize_lossy(request(self.music(path, false), tx).await?)
    }
    pub async fn init(&mut self, tx: &Sender) -> Result<()> {
        let status: Status = self.get("/account/status", tx).await?;
        self.uid = status.uid().unwrap_or_default();
        Ok(())
    }
    pub async fn user_playlists_list(&self, tx: &Sender) -> Result<Vec<Playlist>> {
        self.get(&format!("/users/{}/playlists/list", self.uid), tx)
            .await
    }
    pub async fn liked_playlists(&self, tx: &Sender) -> Result<Vec<Like>> {
        self.get(&format!("/users/{}/likes/playlists", self.uid), tx)
            .await
    }
    pub async fn liked_tracks(&self, tx: &Sender) -> Result<TracksList> {
        let mut v = request(
            self.music(&format!("/users/{}/likes/tracks", self.uid), false),
            tx,
        )
        .await?;
        if let Some(lib) = v.get_mut("library") {
            return deserialize_lossy(lib.take());
        }
        deserialize_lossy(v)
    }
    pub async fn playlist(&self, path: &str, tx: &Sender) -> Result<Playlist> {
        self.get(path, tx).await
    }
    pub async fn tracks(&self, ids: &[String], tx: &Sender) -> Result<Vec<Track>> {
        let mut fields = vec![("with-positions", "true")];
        fields.extend(ids.iter().map(|id| ("track-ids", id.as_str())));
        deserialize_lossy(request(self.music("/tracks", true).form(&fields), tx).await?)
    }
    pub async fn track_download_info(&self, id: &str, tx: &Sender) -> Result<Vec<DownloadInfo>> {
        self.get(&format!("/tracks/{id}/download-info"), tx).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Event;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::mpsc,
        thread,
    };
    #[tokio::test]
    async fn challenge_waits_for_a_click_then_retries_same_request() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let (seen, count) = mpsc::channel();
        let worker = thread::spawn(move || {
            for i in 0..2 {
                let (mut stream, _) = server.accept().unwrap();
                let mut buf = [0; 512];
                let len = stream.read(&mut buf).unwrap();
                assert!(buf[..len].starts_with(b"GET /track/55 "));
                seen.send(i).unwrap();
                if i == 0 {
                    write!(stream,"HTTP/1.1 302 Found\r\nLocation: https://passport.yandex.ru/showcaptcha?key=example\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                } else {
                    let body = r#"{"result":55}"#;
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                }
            }
        });
        let (sender, events) = mpsc::channel();
        let ctx = Sender::new(sender, Default::default());
        let req = Http::builder()
            .no_proxy()
            .redirect(Policy::none())
            .build()
            .unwrap()
            .get(format!("http://{address}/track/55"));
        let task = tokio::spawn(async move { request(req, &ctx).await });
        let check = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Ok(Event::Challenge(c)) = events.try_recv() {
                    break c;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(check.link.unwrap().path(), "/showcaptcha");
        assert_eq!(count.try_recv().unwrap(), 0);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(count.try_recv().is_err() && !task.is_finished());
        check.resume.send(()).unwrap();
        assert_eq!(task.await.unwrap().unwrap(), 55);
        assert_eq!(count.try_recv().unwrap(), 1);
        worker.join().unwrap();
    }
}
