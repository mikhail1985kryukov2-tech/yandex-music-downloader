#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod api;
mod captcha;
mod covers;
mod download;
mod icon;
mod library;
mod settings;
mod ui;

use api::Client;
use download::{Progress, State};
use eframe::egui;
use library::{Song, Source};
use std::sync::mpsc;
type Result<T> = std::result::Result<T, String>;
const APP_NAME: &str = "Yandex music downloader";

enum Event {
    Challenge(captcha::Challenge),
    Code(String, &'static str),
    Online(Client),
    Choices(Vec<(Source, String)>, bool),
    Reading(usize, usize),
    Songs(Source, String, Vec<Song>, usize),
    Progress(Progress),
    Track(usize, State),
    Finished(Result<()>),
}

#[derive(Clone)]
struct Sender {
    sender: mpsc::Sender<Event>,
    ctx: egui::Context,
    check: tokio::sync::watch::Sender<bool>,
    cooldown: std::sync::Arc<std::sync::Mutex<Option<tokio::time::Instant>>>,
}

impl Sender {
    fn new(sender: mpsc::Sender<Event>, ctx: egui::Context) -> Self {
        Self {
            sender,
            ctx,
            check: tokio::sync::watch::channel(false).0,
            cooldown: Default::default(),
        }
    }

    async fn ready(&self) {
        if *self.check.borrow() {
            let mut changes = self.check.subscribe();
            let _ = changes.wait_for(|pending| !pending).await;
        }
    }

    fn defer_api(&self, seconds: u64) {
        let next =
            tokio::time::Instant::now() + std::time::Duration::from_secs(seconds.clamp(1, 3600));
        let mut until = self.cooldown.lock().unwrap();
        *until = Some(until.map_or(next, |last| last.max(next)));
    }

    async fn api_ready(&self) {
        loop {
            self.ready().await;
            let cooldown = *self.cooldown.lock().unwrap();
            if let Some(deadline) = cooldown
                && deadline > tokio::time::Instant::now()
            {
                tokio::time::sleep_until(deadline).await;
            } else {
                break;
            }
        }
    }
    fn send(&self, event: Event) {
        if self.sender.send(event).is_ok() {
            self.ctx.request_repaint();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Login,
    Read,
    Download,
}

struct Task {
    action: Action,
    rx: mpsc::Receiver<Event>,
    handle: tokio::task::JoinHandle<()>,
}
impl Drop for Task {
    fn drop(&mut self) {
        self.handle.abort();
    }
}
impl Task {
    fn start<F: Future<Output = Result<()>> + Send + 'static>(
        ctx: &egui::Context,
        action: Action,
        make: impl FnOnce(Sender) -> F,
    ) -> Self {
        let (sender, rx) = mpsc::channel();
        let done = Sender::new(sender, ctx.clone());
        let future = make(done.clone());
        let handle = tokio::spawn(async move {
            done.send(Event::Finished(future.await));
        });
        Self { action, rx, handle }
    }
}

fn main() -> eframe::Result {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(settings::MAX_PARALLEL)
        .enable_all()
        .build()
        .expect("runtime");
    let _guard = rt.enter();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(ui::SMALL)
            .with_min_inner_size(ui::SMALL)
            .with_icon(ui::icon())
            .with_resizable(true),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(|cc| Ok(Box::new(ui::App::new(&cc.egui_ctx)))),
    )
}
