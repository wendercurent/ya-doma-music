//! Экран обновления TV. Автопроверка никогда не скачивает и не устанавливает APK.
use crate::{sys, App, Prof};
use slint::ComponentHandle;
use std::cell::RefCell;
use yamusic_core::update::tv::{Channel, Release};

const FEED: Channel<'static> = Channel {
    repository: env!("CARGO_PKG_REPOSITORY"),
    version: env!("TV_VERSION"),
    abi: if cfg!(target_arch = "arm") {
        "armeabi-v7a"
    } else if cfg!(target_arch = "aarch64") {
        "arm64-v8a"
    } else {
        "x86_64"
    },
};

thread_local! {
    // Только явное нажатие может создать запрос, продолжаемый после настроек Android.
    static WAITING: RefCell<Option<Release>> = const { RefCell::new(None) };
}

fn dispatch(f: impl FnOnce(&App) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = crate::UI.get().and_then(|weak| weak.upgrade()) {
            f(&ui);
        }
    });
}

fn finish(ui: &App, message: &str) {
    let profile = ui.global::<Prof>();
    profile.set_update_busy(false);
    profile.set_update_status(message.into());
}

pub fn bind(ui: &App) {
    let _ = std::fs::remove_file(sys::cache_base().join("tv-update.apk"));
    let weak = ui.as_weak();
    ui.global::<Prof>().on_update_now(move || {
        if let Some(ui) = weak.upgrade() {
            check(&ui, true);
        }
    });
}

pub fn check(ui: &App, manual: bool) {
    let p = ui.global::<Prof>();
    if p.get_update_busy() {
        return;
    }
    p.set_update_busy(true);
    p.set_update_status("Проверяем GitHub…".into());
    std::thread::spawn(move || {
        let result = FEED.latest();
        dispatch(move |ui| {
            let p = ui.global::<Prof>();
            if !manual && !p.get_updates() {
                finish(ui, "");
                return;
            }
            match result {
                Ok(Some(release)) => {
                    p.set_update(release.version.as_str().into());
                    if manual && (p.get_screen() == 2 || !ui.get_logged_in()) {
                        request_install(ui, release, true);
                    } else {
                        finish(ui, "Доступно обновление. Нажмите ОК, чтобы скачать");
                    }
                }
                Ok(None) => {
                    p.set_update("".into());
                    finish(ui, "Установлена последняя версия");
                }
                Err(e) => finish(ui, if manual { e } else { "" }),
            }
        });
    });
}

fn request_install(ui: &App, release: Release, ask: bool) {
    let p = ui.global::<Prof>();
    match sys::install_permission(ask) {
        Some(0) => {}
        Some(1) => {
            WAITING.with(|waiting| *waiting.borrow_mut() = Some(release));
            p.set_update_status("Разрешите установку и вернитесь в приложение".into());
            return;
        }
        Some(2) => return finish(ui, "Установка не разрешена. Нажмите ОК, чтобы повторить"),
        _ => return finish(ui, "Разрешите установку приложений в настройках Android"),
    }
    p.set_update_status("Скачиваем APK… 0%".into());
    std::thread::spawn(move || {
        let path = sys::cache_base().join("tv-update.apk");
        let downloaded = FEED.download(&release, &path, |percent| {
            dispatch(move |ui| {
                let text = if percent == 100 {
                    "Проверяем файл и подпись…".to_string()
                } else {
                    format!("Скачиваем APK… {percent}%")
                };
                ui.global::<Prof>().set_update_status(text.into());
            });
        });
        let message = match downloaded {
            Ok(()) => match sys::install_apk(&release.version, FEED.abi) {
                Some(message) if message.is_empty() => {
                    "Подтвердите установку в окне Android".to_string()
                }
                Some(message) => message,
                None => "Не удалось открыть установщик Android".to_string(),
            },
            Err(e) => e.to_string(),
        };
        let _ = std::fs::remove_file(path);
        dispatch(move |ui| finish(ui, &message));
    });
}

pub fn resumed() {
    dispatch(|ui| {
        if let Some(release) = WAITING.with(|w| w.borrow_mut().take()) {
            request_install(ui, release, false);
        }
    });
}
