use crate::{Event, Sender};
use reqwest::{Url, header::HeaderMap};
use serde_json::Value;
use tokio::sync::oneshot;

pub struct Challenge {
    pub link: Option<Url>,
    pub resume: oneshot::Sender<()>,
}

impl Sender {
    // The worker is suspended here. A click only permits a fresh request.
    // Whether the check passed is determined exclusively by the service.
    pub async fn wait_for_user(&self, link: Option<Url>) -> yamuse::Result<()> {
        // Share one prompt between workers hit by the same challenge.
        if self.check.send_replace(true) {
            self.ready().await;
            return Ok(());
        }
        let (resume, rx) = oneshot::channel();
        self.send(Event::Challenge(Challenge { link, resume }));
        let result = rx.await;
        self.check.send_replace(false);
        result.map_err(|_| yamuse::Error::DeviceAuth("cancelled".into()))
    }
}

pub fn is_challenge(url: &Url) -> bool {
    let path = url.path().to_ascii_lowercase();
    path.contains("captcha") || path.contains("checkhuman")
}

fn safe(url: Url) -> Option<Url> {
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.as_str().len() > 8192
    {
        return None;
    }
    let h = url.host_str()?;
    if !matches!(
        h,
        "ya.ru"
            | "yandex.ru"
            | "yandex.com"
            | "www.yandex.ru"
            | "passport.yandex.ru"
            | "passport.yandex.com"
            | "id.yandex.ru"
            | "oauth.yandex.ru"
            | "music.yandex.ru"
            | "music.yandex.com"
            | "api.music.yandex.net"
            | "smartcaptcha.yandexcloud.net"
            | "captcha.yandex.ru"
            | "smartcaptcha.cloud.yandex.ru"
            | "smartcaptcha.yandex.ru"
    ) {
        return None;
    }
    let lower = url.as_str().to_lowercase();
    if !is_challenge(&url) && !h.contains("captcha") {
        return None;
    }
    if [
        "access_token",
        "oauth_token",
        "refresh_token",
        "device_code",
        "client_secret",
        "authorization=",
    ]
    .iter()
    .any(|s| lower.contains(s))
    {
        return None;
    }
    Some(url)
}

fn marker(s: &str) -> bool {
    let s = s.to_lowercase();
    s.contains("captcha") || s.contains("капч") || s.contains("каптч")
}

fn resolve(base: &Url, raw: &str) -> Option<Url> {
    let raw = raw.trim();
    if raw.starts_with("https://") || raw.starts_with('/') || raw.starts_with("showcaptcha?") {
        base.join(raw).ok()
    } else {
        None
    }
}

pub fn detect(
    base: &Url,
    headers: &HeaderMap,
    object: Option<&Value>,
    html: Option<&str>,
) -> Option<Option<Url>> {
    let mut matched = headers
        .get("x-yandex-captcha")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| !matches!(s, "0" | "false" | "none" | ""));
    if is_challenge(base) {
        return Some(safe(base.clone()));
    }
    for key in [
        "location",
        "x-yandex-captcha-url",
        "x-captcha-url",
        "x-yandex-captcha",
    ] {
        if let Some(url) = headers
            .get(key)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| resolve(base, s))
            && (is_challenge(&url) || url.host_str().is_some_and(|h| h.contains("captcha")))
        {
            return Some(safe(url));
        }
    }
    if let Some(v) = object {
        for node in [
            Some(v),
            v.get("error"),
            v.get("result"),
            v.get("captcha"),
            v.pointer("/error/captcha"),
            v.get("data"),
        ]
        .into_iter()
        .flatten()
        {
            matched |= node.as_str().is_some_and(marker);
            for k in [
                "name",
                "message",
                "error_description",
                "errorDescription",
                "type",
                "code",
                "status",
            ] {
                matched |= node.get(k).and_then(Value::as_str).is_some_and(marker);
            }
            for key in [
                "captchaUrl",
                "captcha_url",
                "x_captcha_url",
                "captchaLink",
                "captcha",
                "url",
                "redirectUrl",
                "redirect_url",
            ] {
                if let Some(raw) = node.get(key).and_then(Value::as_str) {
                    if key.to_lowercase().contains("captcha") {
                        matched = true;
                    }
                    if let Some(url) = resolve(base, raw).and_then(safe) {
                        return Some(Some(url));
                    }
                }
            }
        }
    }
    if let Some(body) = html {
        let lower = body.to_lowercase();
        matched |= [
            "showcaptcha",
            "smartcaptcha",
            "checkcaptcha",
            "подтвердите, что вы не робот",
            "<title>captcha",
        ]
        .iter()
        .any(|s| lower.contains(s));
        if matched {
            for field in body.split(['"', '\'', ' ', '\n', '<', '>']) {
                if marker(field)
                    && let Some(url) = resolve(base, &field.replace("&amp;", "&")).and_then(safe)
                {
                    return Some(Some(url));
                }
            }
        }
    }
    matched.then_some(None)
}

pub fn redirection(url: &Url) -> Option<Url> {
    safe(url.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn concurrent_challenges_block_the_queue_with_one_prompt() {
        let (sender, rx) = std::sync::mpsc::channel();
        let tx = Sender::new(sender, Default::default());
        let first = tx.clone();
        let a = tokio::spawn(async move { first.wait_for_user(None).await });
        tokio::task::yield_now().await;
        let Event::Challenge(prompt) = rx.try_recv().unwrap() else {
            panic!("no prompt")
        };
        let second = tx.clone();
        let b = tokio::spawn(async move { second.wait_for_user(None).await });
        let queued = tokio::spawn(async move { tx.ready().await });
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        assert!(rx.try_recv().is_err());
        assert!(!queued.is_finished() && !a.is_finished() && !b.is_finished());
        prompt.resume.send(()).unwrap();
        a.await.unwrap().unwrap();
        b.await.unwrap().unwrap();
        queued.await.unwrap();
    }
    #[test]
    fn headers_json_and_html() {
        let base = Url::parse("https://api.music.yandex.net/account/status").unwrap();
        let mut h = HeaderMap::new();
        assert_eq!(
            detect(
                &base,
                &h,
                Some(&serde_json::json!({"error":"forbidden"})),
                None
            ),
            None
        );
        h.insert(
            "location",
            "https://passport.yandex.ru/showcaptcha?key=abc"
                .parse()
                .unwrap(),
        );
        assert_eq!(
            detect(&base, &h, None, None).unwrap().unwrap().host_str(),
            Some("passport.yandex.ru")
        );
        h.clear();
        h.insert("x-yandex-captcha", "captcha".parse().unwrap());
        assert_eq!(detect(&base, &h, None, None), Some(None));
        h.clear();
        let v = serde_json::json!({"error":{"name":"captcha_required","captchaUrl":"https://yandex.ru/showcaptcha?k=2"}});
        assert!(detect(&base, &h, Some(&v), None).unwrap().is_some());
        assert_eq!(
            detect(&base, &h, None, Some("<title>SmartCaptcha</title>")),
            Some(None)
        );
        for raw in [
            "https://passport.yandex.ru.evil.org/showcaptcha",
            "https://evil.org@ya.ru/showcaptcha",
            "http://yandex.ru/showcaptcha",
            "https://ya.ru/showcaptcha?access_token=X",
        ] {
            assert!(redirection(&Url::parse(raw).unwrap()).is_none());
        }
    }
}
