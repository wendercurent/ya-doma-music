//! Продление входа на Android. Все изменения аккаунта происходят в потоке UI.
mod schedule;

use crate::{home, now, pages, profile, App, IMAGES};
use slint::ComponentHandle;
use std::{cell::RefCell, sync::Arc};
use yamusic_core::api::{self, auth, Api};
use yamusic_core::config::{self, Config};
use yamusic_core::player::{Cmd, Player, Status};

#[derive(Default)]
struct Session {
    refresh: Option<String>,
    expires: Option<u64>,
    schedule: schedule::Schedule,
}

thread_local! {
    static SESSION: RefCell<Session> = RefCell::default();
}

pub fn start(c: &Config) {
    SESSION.with(|s| {
        *s.borrow_mut() = Session {
            refresh: c.refresh_token.clone(),
            expires: c.token_expires,
            ..Session::default()
        };
    });
}

pub fn clear() {
    SESSION.with(|s| *s.borrow_mut() = Session::default());
}

/// Фоновый ответ от прежнего аккаунта или прежнего токена нельзя применить к новому.
pub fn current(api: &Arc<Api>) -> bool {
    now::api().is_some_and(|active| Arc::ptr_eq(&active, api))
}

pub fn deliver(api: Arc<Api>, f: impl FnOnce() + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if current(&api) {
            f();
        }
    });
}

enum Outcome {
    Renewed(auth::Token),
    StillValid,
    Login,
    Retry,
}

fn renew(api: &Api, refresh: Option<String>) -> Outcome {
    if let Some(refresh) = refresh {
        match auth::refresh_session(&refresh) {
            Ok(token) => return Outcome::Renewed(token),
            Err(auth::RefreshError::Other(_)) => return Outcome::Retry,
            Err(auth::RefreshError::Rejected) => {}
        }
    }
    // У старых установок нет refresh-токена. Отказ конкретной страницы
    // ещё не означает, что весь аккаунт недоступен.
    match api.account() {
        Ok(_) => Outcome::StillValid,
        Err(e) if api::is_auth_error(&e) => Outcome::Login,
        Err(_) => Outcome::Retry,
    }
}

pub fn check(ui: &App, player: &Player, status: &Status) {
    let Some(api) = now::api() else { return };
    let player_401 = matches!(status, Status::Failed(e) if api::is_auth_error(e));
    let now = config::now_secs();
    let request = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let expires = s.refresh.as_ref().and(s.expires);
        s.schedule.begin(now, expires, api.take_unauthorized(), player_401).then(|| s.refresh.clone())
    });
    let Some(refresh) = request else { return };
    let (weak, player) = (ui.as_weak(), player.clone());
    std::thread::spawn(move || {
        let outcome = renew(&api, refresh);
        deliver(api, move || {
            let Some(ui) = weak.upgrade() else { return };
            finish(&ui, &player, outcome);
        });
    });
}

fn finish(ui: &App, player: &Player, outcome: Outcome) {
    let now = config::now_secs();
    SESSION.with(|s| s.borrow_mut().schedule.finish(now, matches!(outcome, Outcome::Retry)));
    match outcome {
        Outcome::Renewed(token) => {
            let mut c = Config::load();
            c.token = Some(token.access.clone());
            c.token_expires = token.expires_in.map(|n| now.saturating_add(n));
            SESSION.with(|s| {
                let mut s = s.borrow_mut();
                s.expires = c.token_expires;
                if token.refresh.is_some() {
                    s.refresh = token.refresh;
                }
                c.refresh_token = s.refresh.clone();
            });
            c.save();
            let api = Arc::new(Api::new(&token.access));
            player.send(Cmd::UpdateToken(token.access));
            let images = IMAGES.with(Clone::clone);
            now::start(ui, api.clone(), images.clone());
            now::set_uid(&player.state().uid);
            pages::renew(ui, api.clone());
            if home::wheel_item(0).is_none() {
                home::start(ui, api.clone(), images);
            }
            profile::start(ui, api);
        }
        Outcome::Login => crate::end_session(ui, player, false),
        Outcome::StillValid => {
            // Срок действия основного токена ещё не вышел.
            if SESSION.with(|s| s.borrow_mut().refresh.take()).is_some() {
                let mut c = Config::load();
                c.forget_refresh();
                c.save();
            }
            if matches!(player.state().status, Status::Failed(e) if api::is_auth_error(&e)) {
                if let Some(api) = now::api() {
                    player.send(Cmd::UpdateToken(api.token().to_owned()));
                }
            }
        }
        Outcome::Retry => {} // Временная ошибка сети не должна выкидывать на экран входа.
    }
}
