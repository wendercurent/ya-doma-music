//! Пульт работает на тех же элементах, что и палец. Читаем только созданные
//! Slint строки, не держим живыми старые страницы и не эмулируем координаты тапа.
//! Привязка к API i-slint-core 1.19.1 ограничена этим модулем.
#[path = "tv/navigation.rs"]
mod navigation;

use crate::{App, Tv};
use i_slint_core::{
    accessibility::{AccessibilityAction, AccessibleStringProperty},
    item_tree::{
        visit_items, ItemRc, ItemVisitorResult, ItemWeak, ParentItemTraversalMode, TraversalOrder,
    },
    items::{Clip, Flickable, ItemRef, ScrollBehavior, TouchArea},
    window::WindowInner,
};
use navigation::{reveal, Key, Rect};
use slint::{
    platform::Key as SlintKey, ComponentHandle, LogicalPosition, SharedString, Timer, TimerMode,
};
use std::{cell::RefCell, collections::VecDeque, rc::Rc, time::Duration};

fn rect(item: &ItemRc) -> Rect {
    let g = item.geometry();
    let p = item.map_to_window(g.origin);
    Rect {
        x: p.x,
        y: p.y,
        w: g.size.width,
        h: g.size.height,
    }
}

fn bounds(ui: &App) -> Rect {
    let size = ui.window().size().to_logical(ui.window().scale_factor());
    Rect {
        w: size.width,
        h: size.height.min(ui.get_tv_height()),
        ..Rect::default()
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Zone {
    #[default]
    Body,
    Rail,
    Mini,
    List,
}

struct Target {
    item: ItemRc,
    area: Rect,
    zone: Zone,
    id: SharedString,
}

impl Target {
    fn activate(&self) {
        match self.id.as_str() {
            "wheel" | "seek" | "open-player" => {
                self.item.accessible_action(&AccessibilityAction::Default)
            }
            _ => {
                if let Some(t) = self.item.downcast::<TouchArea>() {
                    t.as_pin_ref().clicked.call(&());
                }
            }
        }
    }

    fn hint(&self, adjusting: bool) -> &'static str {
        match self.id.as_str() {
            "eq" if adjusting => "↑ ↓  Громкость полосы     ОК  Готово",
            "eq" => "ОК  Настроить полосу",
            "seek" => "← −10 с     ОК  Пауза / пуск     +10 с →",
            "minutes" => "← −1 мин     +1 мин →",
            "open-player" => "ОК  Открыть плеер",
            "query" => "ОК  Ввести запрос",
            "search" => "Поиск",
            "profile" => "Профиль",
            "settings" => "Настройки",
            "sign-out" => "Выйти из аккаунта",
            "more" => "Меню трека",
            "open-devices" => "Слушать на устройстве",
            "open-queue" => "Очередь",
            "open-quality" => "Качество звука",
            "open-timer" => "Таймер сна",
            "toggle-lyrics" => "Текст трека",
            "expand-lyrics" => "ОК  На весь экран",
            "collapse-lyrics" => "←  Устройства     ОК  Свернуть     →  Очередь",
            "shuffle" => "Перемешать",
            "repeat" => "Повтор",
            _ => "",
        }
    }
}

#[derive(Default)]
struct Screen {
    targets: Vec<Target>,
    scrolls: Vec<ItemRc>,
    bounds: Rect,
    mini_y: Option<f32>,
}

#[derive(Clone, Copy)]
struct Branch {
    active: bool,
    zone: Zone,
    selected_tab: bool,
}

fn scroll_by(item: &ItemRc, dx: f32, dy: f32) -> bool {
    let Some(f) = item.downcast::<Flickable>() else {
        return false;
    };
    let f = f.as_pin_ref();
    let (x, y) = (f.content_x().0, f.content_y().0);
    f.scroll_to(
        item,
        LogicalPosition::new(dx - x, dy - y),
        ScrollBehavior::Instant,
    );
    (x - f.content_x().0).abs() > 0.5 || (y - f.content_y().0).abs() > 0.5
}

fn ancestors(item: &ItemRc) -> impl Iterator<Item = ItemRc> {
    std::iter::successors(Some(item.clone()), |i| {
        i.parent_item(ParentItemTraversalMode::StopAtPopups)
    })
    .skip(1)
}

impl Screen {
    fn read(ui: &App) -> Self {
        let mut screen = Self {
            bounds: bounds(ui),
            ..Self::default()
        };
        let Some(root) = WindowInner::from_pub(ui.window()).window_item_rc() else {
            return screen;
        };
        let layer = ui.get_tv_layer();
        let branch = Branch {
            active: layer.is_empty(),
            zone: Zone::Body,
            selected_tab: false,
        };
        visit_items(
            root.item_tree(),
            TraversalOrder::BackToFront,
            |tree, item, index, parent| {
                use ItemVisitorResult::{Continue, SkipChildren};
                if let Some(c) = ItemRef::downcast_pin::<Clip>(item) {
                    if c.is_visibility_clip() && c.clip() {
                        return SkipChildren;
                    }
                }
                let node = ItemRc::new(tree.clone(), index);
                let mut branch = *parent;
                let mut id = SharedString::default();
                if node.is_accessible() {
                    id = node
                        .accessible_string_property(AccessibleStringProperty::Id)
                        .unwrap_or_default();
                    if let Some(name) = id.strip_prefix("layer:") {
                        branch.active = name == layer.as_str();
                        branch.zone = Zone::Body;
                    }
                    match id.as_str() {
                        "skip" => return SkipChildren,
                        "tab" | "tab-selected" => {
                            branch.zone = Zone::Rail;
                            branch.selected_tab = id == "tab-selected";
                        }
                        "mini" => {
                            branch.zone = Zone::Mini;
                            if branch.active {
                                screen.mini_y = Some(rect(&node).y);
                            }
                        }
                        "catalogue" => branch.zone = Zone::List,
                        _ => {}
                    }
                }
                // В полноэкранном тексте остаются видны две кнопки шапки плеера.
                if branch.active
                    || (layer == "lyrics" && matches!(id.as_str(), "open-devices" | "open-queue"))
                {
                    if ItemRef::downcast_pin::<Flickable>(item).is_some() {
                        screen.scrolls.push(node.clone());
                    }
                    if let Some(t) = ItemRef::downcast_pin::<TouchArea>(item) {
                        let slider = matches!(id.as_str(), "seek" | "minutes" | "eq");
                        if t.enabled() && (t.clicked.has_handler() || slider) {
                            let area = rect(&node);
                            if branch.selected_tab {
                                id = "tab-selected".into();
                            }
                            if area.is_control() {
                                screen.targets.push(Target {
                                    item: node,
                                    area,
                                    id,
                                    zone: branch.zone,
                                });
                            }
                        }
                    }
                }
                Continue(branch)
            },
            branch,
        );
        screen
    }

    fn default_target(&self, view: &str) -> Option<&Target> {
        let visible = |t: &&Target| t.item.is_visible() && t.area.intersect(self.bounds).h > 4.0;
        if view == "logout" {
            return self.targets.last();
        }
        self.targets.iter().filter(visible).min_by_key(|t| {
            let priority = match (t.zone, t.id.as_str()) {
                (_, "query" | "play" | "settings" | "collapse-lyrics") => 0,
                (Zone::List, _) => 1,
                (Zone::Body, _) => 2,
                (Zone::Mini, _) => 3,
                (Zone::Rail, "tab-selected") => 4,
                _ => 5,
            };
            (priority, t.area.y.round() as i32, t.area.x.round() as i32)
        })
    }

    fn next(&self, from: &Target, key: Key, view: &str) -> Option<&Target> {
        if from.zone == Zone::Rail && key == Key::Right {
            return self.default_target("").filter(|t| t.zone != Zone::Rail);
        }
        let by_id = |id: &str| self.targets.iter().find(|t| t.id == id);
        match (view, from.id.as_str(), key) {
            ("player", "play", Key::Down) if by_id("toggle-lyrics").is_some() => {
                return by_id("toggle-lyrics");
            }
            ("player", "toggle-lyrics", Key::Up) => return by_id("play"),
            ("player", "expand-lyrics", Key::Right) => return by_id("toggle-lyrics"),
            ("lyrics", "collapse-lyrics", Key::Right | Key::Up) => return by_id("open-queue"),
            ("lyrics", "collapse-lyrics", Key::Left) => return by_id("open-devices"),
            ("lyrics", "open-queue" | "open-devices", Key::Down) => return by_id("collapse-lyrics"),
            _ => {}
        }
        let nearest = |zone, direction: f32| {
            self.targets
                .iter()
                .filter(|t| {
                    t.zone == zone
                        && t.item.is_visible()
                        && (t.area.cy() - from.area.cy()) * direction > 4.0
                        && t.area.intersect(self.bounds).w > 4.0
                })
                .min_by(|a, b| {
                    let cost = |t: &Target| {
                        (t.area.cy() - from.area.cy()).abs() * 4.0
                            + (t.area.cx() - from.area.cx()).abs()
                    };
                    cost(a).total_cmp(&cost(b))
                })
        };
        // Из строки поиска спускаемся на первый результат, а не в центр полки.
        if from.id == "query" && key == Key::Down {
            if let Some(first) = self
                .targets
                .iter()
                .filter(|t| {
                    t.zone == Zone::List
                        && t.item.is_visible()
                        && t.area.y >= from.area.bottom() - 8.0
                        && t.area.x > 0.0
                })
                .min_by_key(|t| (t.area.y as i32, t.area.x as i32))
            {
                return Some(first);
            }
        }
        if view == "wave" && from.zone != Zone::Rail {
            // Карточки волн идут по дуге и переиспользуются по кругу. Стрелки
            // вверх и вниз дают два предсказуемых выхода из этой ленты.
            let wheel = || {
                self.targets
                    .iter()
                    .filter(|t| t.id == "wheel")
                    .min_by(|a, b| a.area.cy().total_cmp(&b.area.cy()))
            };
            match (from.id.as_str(), key) {
                ("wheel", Key::Up) => return by_id("search"),
                ("wheel", Key::Down) => return by_id("open-player").or_else(|| by_id("play")),
                ("search", Key::Down) => return wheel().or_else(|| by_id("play")),
                ("search", Key::Left) => return by_id("play"),
                (_, Key::Down) if from.area.cy() > self.bounds.cy() => {
                    if let Some(card) = wheel() {
                        return Some(card);
                    }
                }
                _ => {}
            }
        }
        let score = |t: &Target| {
            if from.item == t.item {
                return None;
            }
            if from.zone == Zone::Rail && t.zone != Zone::Rail {
                return None;
            }
            if from.zone != Zone::Rail && t.zone == Zone::Rail {
                return None;
            }
            // Закреплённая стрелка ближе, чем строка за заголовком раздела.
            // Оставляем её для запасного перехода вверх с первой строки.
            if view == "profile-2" && key == Key::Up && t.id == "back" {
                return None;
            }
            if from.id == "wheel" && key.horizontal() && t.id != "wheel" {
                return None;
            }
            if from.id != "wheel" && t.id == "wheel" && !t.item.is_visible() {
                return None;
            }
            if from.id == "wheel" && !key.horizontal() && t.id == "wheel" {
                return None;
            }
            if from.zone == Zone::Mini && key.horizontal() && t.zone != Zone::Mini {
                return None;
            }
            if from.zone != Zone::Mini && t.zone == Zone::Mini {
                return None;
            }
            if !key.horizontal() && (t.area.right() <= 0.0 || t.area.x >= self.bounds.w) {
                return None;
            }
            if key.horizontal() && (t.area.bottom() <= 0.0 || t.area.y >= self.bounds.h) {
                return None;
            }
            if from.id == "wheel" && t.id == "wheel" {
                let dx = t.area.cx() - from.area.cx();
                return ((dx > 0.0) == (key == Key::Right)).then_some(dx.abs());
            }
            let s = from.area.score(t.area, key)?;
            // Далёкая кнопка в другой строке не должна мешать выходу в боковое меню.
            if key.horizontal()
                && (t.area.cy() - from.area.cy()).abs() >= (t.area.h + from.area.h) * 0.5
            {
                return None;
            }
            Some(s)
        };
        self.targets
            .iter()
            .filter_map(|t| Some((t, score(t)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(t, _)| t)
            .or_else(|| match key {
                Key::Up if view == "wave" && from.zone == Zone::Body => by_id("search"),
                Key::Right if view == "wave" && from.zone == Zone::Body => self
                    .targets
                    .iter()
                    .filter(|t| t.id == "wheel")
                    .min_by(|a, b| a.area.cy().total_cmp(&b.area.cy())),
                Key::Left if from.zone != Zone::Rail => {
                    self.targets.iter().find(|t| t.id == "tab-selected")
                }
                Key::Up if from.zone != Zone::Rail => nearest(Zone::Body, -1.0),
                Key::Down if from.zone == Zone::Body => nearest(Zone::List, 1.0)
                    .or_else(|| nearest(Zone::Body, 1.0))
                    .or_else(|| self.targets.iter().find(|t| t.zone == Zone::Mini)),
                Key::Down if from.zone != Zone::Mini => {
                    self.targets.iter().find(|t| t.zone == Zone::Mini)
                }
                _ => None,
            })
    }

    // Вложенные горизонтальные полки прокручиваются до вертикального списка.
    fn reveal(&self, t: &Target, view: &str) {
        for parent in ancestors(&t.item) {
            let Some(f) = parent.downcast::<Flickable>() else {
                continue;
            };
            let f = f.as_pin_ref();
            let mut viewport = rect(&parent).intersect(self.bounds);
            if viewport.w < 1.0 || viewport.h < 1.0 {
                continue;
            }
            let area = rect(&t.item);
            let dx = if t.id == "wheel" {
                area.cx() - viewport.cx()
            } else {
                reveal(
                    area.x,
                    area.right(),
                    viewport.x + 8.0,
                    viewport.right() - 8.0,
                )
            };
            let mut dy = 0.0;
            if f.content_height().0 > viewport.h {
                let top = match (t.zone, view) {
                    (Zone::List, _) => 68.0,
                    (_, "player") => 68.0,
                    _ => 0.0,
                };
                if let Some(y) = self.mini_y {
                    viewport.h = viewport.h.min(y - viewport.y);
                }
                dy = reveal(
                    area.y,
                    area.bottom(),
                    viewport.y.max(top) + 8.0,
                    viewport.bottom() - 8.0,
                );
            }
            if dx.abs() > 0.5 || dy.abs() > 0.5 {
                scroll_by(&parent, dx, dy);
            }
        }
    }
}

// ItemWeak нужен для динамических повторителей. При возвращении на страницу
// Slint создаёт её заново. В настройках у каждой строки есть постоянный id.
// В динамических списках id повторяется, там оставляем поиск по геометрии.
struct Mark {
    item: ItemWeak,
    id: SharedString,
    area: Rect,
    zone: Zone,
}

#[derive(Default)]
struct Remote {
    history: VecDeque<(SharedString, Mark)>,
    adjusting: bool,
    loading: bool,
    pending: bool,
    focus_lyrics: bool,
}

impl Remote {
    fn select(
        &mut self,
        ui: &App,
        target: &Target,
        screen: &Screen,
        view: SharedString,
        reveal_item: bool,
    ) {
        if reveal_item {
            screen.reveal(target, &view);
            // При появлении мини-плеера высота ленты уменьшается в тот же кадр.
            // Повторно доводим карточку до новой нижней границы.
            if view == "player" && screen.mini_y.is_none() {
                screen.reveal(target, &view);
            }
        }
        let area = rect(&target.item);
        let mut clipped = area.intersect(screen.bounds);
        if target.id == "track-row" {
            // «Ещё» находится поверх строки и выделяется отдельно.
            clipped.w = (clipped.w - 56.0).max(0.0);
        }
        let tv = ui.global::<Tv>();
        tv.set_left(clipped.x);
        tv.set_top(clipped.y);
        tv.set_w(clipped.w);
        tv.set_h(clipped.h);
        tv.set_target(target.id.as_str().into());
        tv.set_adjusting(self.adjusting);
        tv.set_hint(target.hint(self.adjusting).into());
        self.history.retain(|(name, _)| name != &view);
        self.history.push_front((
            view,
            Mark {
                item: target.item.downgrade(),
                id: target.id.clone(),
                zone: target.zone,
                area,
            },
        ));
        self.history.truncate(32);
    }

    fn refresh(&mut self, ui: &App) {
        let tv = ui.global::<Tv>();
        if !tv.get_active() || tv.get_editing() {
            return;
        }
        let view = ui.get_tv_view();
        let loading = ui.get_tv_loading();
        if !self.pending && self.loading == loading {
            if let Some((v, mark)) = self.history.front() {
                if v == &view
                    && mark.item.upgrade().is_some_and(|i| {
                        let a = rect(&i);
                        i.is_visible()
                            && a.distance(mark.area) < 1.0
                            && (a.w - mark.area.w).abs() < 1.0
                    })
                {
                    return;
                }
            }
        }
        self.update(ui, None);
    }

    fn update(&mut self, ui: &App, key: Option<Key>) -> bool {
        let view = ui.get_tv_view();
        let tv = ui.global::<Tv>();
        let loading = ui.get_tv_loading();
        let entered = self.history.front().is_none_or(|(v, _)| v != &view);
        if entered {
            self.adjusting = false;
        }
        if key == Some(Key::Back) && !self.adjusting {
            tv.set_w(0.0);
            self.pending = true;
            return false; // штатный Back в app.slint либо выход в лаунчер
        }
        let screen = Screen::read(ui);
        let reset = self.loading && !loading && !entered;
        self.loading = loading;
        self.pending = false;
        let saved = self
            .history
            .iter()
            .find(|(v, _)| v == &view)
            .map(|(_, m)| m);
        let current = saved.filter(|_| !reset).and_then(|mark| {
            screen
                .targets
                .iter()
                .find(|t| t.item.downgrade() == mark.item)
                .or_else(|| {
                    if view != "profile-2" || mark.id.is_empty() {
                        return None;
                    }
                    screen
                        .targets
                        .iter()
                        .find(|t| t.zone == mark.zone && t.id == mark.id)
                })
                .or_else(|| {
                    screen
                        .targets
                        .iter()
                        .filter(|t| t.zone == mark.zone && t.item.is_visible())
                        .min_by(|a, b| {
                            a.area
                                .distance(mark.area)
                                .total_cmp(&b.area.distance(mark.area))
                        })
                })
        });
        let expand = if std::mem::take(&mut self.focus_lyrics) && view == "player" {
            screen.targets.iter().find(|t| t.id == "expand-lyrics")
        } else {
            None
        };
        let Some(t) = expand.or(current).or_else(|| screen.default_target(&view)) else {
            tv.set_w(0.0);
            self.pending = true;
            if let Some(k @ (Key::Up | Key::Down)) = key {
                self.page_scroll(&screen, k);
            }
            return true;
        };
        if t.id != "eq" {
            self.adjusting = false;
        }
        let Some(k) = key else {
            self.select(ui, t, &screen, view, entered || reset || expand.is_some());
            return true;
        };
        if self.adjusting && matches!(k, Key::Ok | Key::Back) {
            self.adjusting = false;
        } else if k == Key::Ok {
            if t.id == "eq" {
                self.adjusting = true;
            } else {
                self.select(ui, t, &screen, view.clone(), false);
                t.activate();
                self.focus_lyrics =
                    t.id == "toggle-lyrics" && ui.global::<crate::Now>().get_lyrics_mode();
                self.pending = true;
                if ui.get_tv_view() != view {
                    tv.set_w(0.0);
                }
                return true;
            }
        } else if (k.horizontal() && matches!(t.id.as_str(), "seek" | "minutes"))
            || (self.adjusting && matches!(k, Key::Up | Key::Down))
        {
            let action = if matches!(k, Key::Right | Key::Up) {
                AccessibilityAction::Increment
            } else {
                AccessibilityAction::Decrement
            };
            t.item.accessible_action(&action);
        } else {
            let next = screen.next(t, k, &view);
            if matches!(k, Key::Up | Key::Down)
                && (t.id == "collapse-lyrics" || next.is_none_or(|n| n.zone == Zone::Mini))
                && t.zone != Zone::Rail
                && self.page_scroll(&screen, k)
            {
                self.pending = true;
                return true;
            }
            if let Some(next) = next {
                if next.id != "eq" {
                    self.adjusting = false;
                }
                self.select(ui, next, &screen, view, true);
                return true;
            }
        }
        self.select(ui, t, &screen, view, false);
        true
    }

    // Текст без кнопок и граница порции виртуального ListView.
    fn page_scroll(&self, screen: &Screen, key: Key) -> bool {
        let direction = if key == Key::Up { -1.0 } else { 1.0 };
        screen.scrolls.iter().any(|s| {
            let h = s.geometry().size.height;
            h > 0.0 && s.is_visible() && scroll_by(s, 0.0, direction * h * 0.55)
        })
    }
}

// Только публичный адрес. Одноразовый код остаётся на экране телевизора.
fn login_qr() -> slint::Image {
    use qrcodegen::{QrCode, QrCodeEcc};
    let Ok(qr) = QrCode::encode_text("https://oauth.yandex.ru/device", QrCodeEcc::Medium) else {
        return slint::Image::default();
    };
    const BORDER: i32 = 4;
    const SCALE: usize = 12;
    let side = (qr.size() + 2 * BORDER) as usize * SCALE;
    let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(side as u32, side as u32);
    for (i, rgb) in pixels.make_mut_bytes().chunks_exact_mut(3).enumerate() {
        let x = (i % side / SCALE) as i32 - BORDER;
        let y = (i / side / SCALE) as i32 - BORDER;
        rgb.fill(if qr.get_module(x, y) { 0 } else { 255 });
    }
    slint::Image::from_rgb8(pixels)
}

pub fn install(ui: &App, is_tv: bool) -> Timer {
    if is_tv {
        ui.set_login_qr(login_qr());
    }
    let remote = Rc::new(RefCell::new(Remote::default()));
    let tv = ui.global::<Tv>();
    tv.set_active(is_tv);
    let weak = ui.as_weak();
    tv.on_refocus(move || {
        if let Some(ui) = weak.upgrade() {
            ui.invoke_refocus();
        }
    });
    let weak = ui.as_weak();
    let nav = remote.clone();
    tv.on_key(move |text, repeat| {
        let Some(ui) = weak.upgrade() else {
            return false;
        };
        let tv = ui.global::<Tv>();
        let key = match text.chars().next() {
            Some(c) if c == char::from(SlintKey::LeftArrow) => Key::Left,
            Some(c) if c == char::from(SlintKey::RightArrow) => Key::Right,
            Some(c) if c == char::from(SlintKey::UpArrow) => Key::Up,
            Some(c) if c == char::from(SlintKey::DownArrow) => Key::Down,
            Some(c) if c == char::from(SlintKey::Return) || c == ' ' => Key::Ok,
            Some(c) if c == char::from(SlintKey::Back) && tv.get_active() => Key::Back,
            _ => return false,
        };
        if repeat && matches!(key, Key::Ok | Key::Back) {
            return true;
        }
        // Приставки с прошивкой для планшета не сообщают UI_MODE_TYPE_TELEVISION.
        if !tv.get_active() {
            ui.set_login_qr(login_qr());
            tv.set_active(true);
        }
        nav.borrow_mut().update(&ui, Some(key))
    });
    let timer = Timer::default();
    let weak = ui.as_weak();
    timer.start(TimerMode::Repeated, Duration::from_millis(80), move || {
        if let Some(ui) = weak.upgrade() {
            remote.borrow_mut().refresh(&ui);
        }
    });
    timer
}
