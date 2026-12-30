//! Отдельная офлайн-сборка для прогона пультом без аккаунта и звука.
//! Запуск на Android: .\build.ps1 -Fast -TvPreview
//! Пример не линкуется с приложением, не открывает сеть и не читает его данные.

#[path = "../src/tv.rs"]
mod tv;
#[allow(dead_code)]
#[path = "../src/sys.rs"]
mod sys;
use slint::{ComponentHandle, Model, ModelRc, VecModel};

slint::include_modules!();

// Изолированный пакет .preview. Проверяем перенос старого формата и чтение
// после перезапуска на вымышленных значениях, не обращаясь к аккаунту.
fn test_secrets(dir: &std::path::Path) -> bool {
    use yamusic_core::config::{self, Config};
    let dir = dir.join("session-test");
    config::init(dir.clone(), dir.clone(), sys::secrets());
    let path = dir.join("config.json");
    if !path.exists() {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, r#"{"token":"demo-access"}"#).unwrap();
        let mut c = Config::load();
        assert_eq!(c.token.as_deref(), Some("demo-access"));
        c.refresh_token = Some("demo-refresh".into());
        c.save();
    }
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("demo-"));
    let mut c = Config::load();
    assert_eq!(c.token.as_deref(), Some("demo-access"));
    assert_eq!(c.refresh_token.as_deref(), Some("demo-refresh"));
    if dir.parent().unwrap().join("test-logout").exists() {
        c.forget_token();
        c.forget_refresh();
        c.save();
        let c = Config::load();
        assert!(c.token.is_none() && c.refresh_token.is_none());
        std::fs::remove_file(path).unwrap();
    }
    true
}

fn catalogue(ui: &App, tab: i32, search: bool) {
    let pages = ui.global::<Pages>();
    let cards = (1..=14)
        .map(|i| PCard {
            title: format!("Подборка {i}").into(),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let mut blocks = vec![PBlock {
        kind: 1,
        title: "Подборки".into(),
        cards: ModelRc::new(VecModel::from(cards)),
        ..Default::default()
    }];
    for section in 0..4 {
        let rows = (1..=40)
            .map(|i| PRow {
                id: (i + section * 40).to_string().into(),
                title: format!("Композиция {}", i + section * 40).into(),
                subtitle: "Исполнитель".into(),
                ..Default::default()
            })
            .collect::<Vec<_>>();
        blocks.push(PBlock {
            kind: 3,
            rows: ModelRc::new(VecModel::from(rows)),
            ..Default::default()
        });
    }
    ui.set_tab(tab);
    pages.set_scroll(0.0);
    ui.global::<Tv>().set_page_id(if search { 5 } else { tab });
    pages.set_page(PPage {
        root: !search,
        search,
        title: ["Волна", "Обзор", "Концерты", "Коллекция"][tab as usize].into(),
        has_search: !search,
        blocks: ModelRc::new(VecModel::from(blocks)),
        ..Default::default()
    });
    pages.set_shown(search || tab > 0);
}

#[no_mangle]
fn android_main(app: slint::android::AndroidApp) {
    let state = app.internal_data_path().unwrap().join("tv-state.json");
    sys::init(&app);
    let secrets_ok = state.with_file_name("test-secrets").exists() && test_secrets(state.parent().unwrap());
    slint::android::init(app).unwrap();
    let ui = App::new().unwrap();
    let _remote = tv::install(&ui, !state.with_file_name("tablet-mode").exists());
    ui.global::<T>().set_dark(true);
    ui.global::<Prof>().set_app_name(env!("APP_NAME").into());
    ui.global::<Prof>().set_version(env!("TV_VERSION").into());
    let weak = ui.as_weak();
    ui.global::<Prof>().on_update_now(move || {
        if let Some(u) = weak.upgrade() {
            u.global::<Prof>().set_update_status("Проверено без сети".into());
        }
    });
    // Не запрашиваем настоящий код. Для проверки первого экрана до запуска
    // примера создайте files/show-welcome в каталоге приложения.
    let welcome = state.with_file_name("show-welcome").exists();
    if state.with_file_name("show-update").exists() {
        ui.global::<Prof>().set_updates(true);
        ui.global::<Prof>().set_update("1.2.3-tv.1".into());
    }
    if welcome {
        ui.set_login_code("DEMO".into());
        let weak = ui.as_weak();
        ui.on_retry_login(move || {
            if let Some(u) = weak.upgrade() {
                u.set_login_code("TEST".into());
            }
        });
    }
    ui.set_logged_in(!welcome);
    ui.set_started(!welcome);
    let now = ui.global::<Now>();
    now.set_has_track(true);
    now.set_title("Тестовый трек".into());
    now.set_artist("Исполнитель".into());
    now.set_artists("Исполнитель".into());
    now.set_has_lyrics(true);
    now.set_lyrics(ModelRc::new(VecModel::from(
        (1..25)
            .map(|i| format!("Строка {i}").into())
            .collect::<Vec<_>>(),
    )));
    now.set_position_text("1:00".into());
    now.set_duration_text("3:20".into());
    now.set_progress(0.3);
    now.set_queue(ModelRc::new(VecModel::from(
        (1..=30)
            .map(|i| Row {
                title: format!("В очереди {i}").into(),
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    )));
    let wheel = (1..=8)
        .map(|i| WheelCard {
            name: format!("Волна {i}").into(),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    ui.set_wheel(ModelRc::new(VecModel::from(wheel)));
    ui.set_wheel_offset(ui.get_wheel_home());
    ui.global::<Prof>()
        .set_eq_gains(ModelRc::new(VecModel::from(vec![0.0; 10])));
    ui.global::<Prof>()
        .set_eq_presets(ModelRc::new(VecModel::from(vec!["Обычный".into()])));
    // Только в примере. Читается через adb shell run-as ...preview без разрешений.
    let weak = ui.as_weak();
    let reporter = slint::Timer::default();
    let mut last = String::new();
    let expire = state.with_file_name("expire-login");
    reporter.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(100),
        move || {
            let Some(u) = weak.upgrade() else { return };
            if u.get_logged_in() && expire.exists() {
                u.invoke_close_layers();
                u.set_logged_in(false);
                u.set_login_code("DEMO".into());
            }
            let tv = u.global::<Tv>();
            let n = u.global::<Now>();
            let s = serde_json::json!({
                "pid": std::process::id(),
                "login_retry": u.get_login_code() == "TEST",
                "login_qr": u.get_login_qr().size().width,
                "tv_active": tv.get_active(),
                "secrets_ok": secrets_ok,
                "update_visible": u.get_update_visible(),
                "update_checked": !u.global::<Prof>().get_update_status().is_empty(),
                "auto_updates": u.global::<Prof>().get_updates(),
                "view": u.get_tv_view().as_str(),
                "focus": [tv.get_left(), tv.get_top(), tv.get_w(), tv.get_h()],
                "target": tv.get_target().as_str(),
                "settings_scroll": u.global::<Prof>().get_settings_scroll(),
                "hint": tv.get_hint().as_str(),
                "playing": n.get_playing(),
                "progress": n.get_progress(),
                "title": n.get_title().as_str(),
                "editing": tv.get_editing(),
                "scroll": u.global::<Pages>().get_scroll(),
                "wheel": u.get_wheel_offset(),
                "adjusting": tv.get_adjusting(),
                "focus_style": u.global::<Prof>().get_focus_style(),
                "eq": u.global::<Prof>().get_eq_on(),
                "gain": u.global::<Prof>().get_eq_gains().iter().sum::<f32>(),
                "query": u.global::<Pages>().get_query().as_str(),
            })
            .to_string();
            if s != last {
                std::fs::write(&state, &s).unwrap();
                last = s;
            }
        },
    );
    let pages = ui.global::<Pages>();
    macro_rules! bind {
        ($obj:expr, $name:ident, |$u:ident $(, $arg:ident)*| $body:expr) => {{
            let weak = ui.as_weak();
            $obj.$name(move |$($arg),*| {
                if let Some($u) = weak.upgrade() { $body }
            });
        }};
    }
    bind!(ui, on_tab_clicked, |u, i| catalogue(&u, i, false));
    bind!(ui.global::<Prof>(), on_eq_band, |u, i, v| {
        u.global::<Prof>()
            .get_eq_gains()
            .set_row_data(i as usize, v);
    });
    bind!(pages, on_back, |u| {
        u.invoke_refocus();
        catalogue(&u, 0, false);
    });
    bind!(pages, on_open_search, |u| catalogue(&u, 0, true));
    bind!(pages, on_menu, |u, section, i| {
        let p = u.global::<Pages>();
        let block = p.get_page().blocks.row_data(section as usize).unwrap();
        p.set_menu_track(block.rows.row_data(i as usize).unwrap());
        p.set_menu_open(true);
    });
    bind!(pages, on_card, |u, _section, i| u
        .global::<Now>()
        .set_title(format!("Подборка {}", i + 1).into()));
    bind!(pages, on_track, |u, section, i| u
        .global::<Now>()
        .set_title(
            format!("Композиция {}", (section - 1) * 40 + i + 1).into()
        ));
    bind!(ui, on_play_wheel, |u, i| u
        .global::<Now>()
        .set_title(format!("Волна {}", i + 1).into()));
    bind!(now, on_play_pause, |u| {
        let n = u.global::<Now>();
        n.set_playing(!n.get_playing());
        n.set_title(
            if n.get_playing() {
                "Воспроизведение"
            } else {
                "Пауза"
            }
            .into(),
        );
    });
    bind!(now, on_jump, |u, i| u
        .global::<Now>()
        .set_title(format!("В очереди {}", i + 1).into()));
    bind!(now, on_skip_seconds, |u, d| {
        let n = u.global::<Now>();
        n.set_progress((n.get_progress() + d / 200.0).clamp(0.0, 1.0));
    });
    bind!(now, on_like, |u| {
        let n = u.global::<Now>();
        n.set_liked(!n.get_liked());
    });
    ui.run().unwrap();
}
