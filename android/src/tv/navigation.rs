//! Геометрия в логических пикселях Slint. Не зависит от Android и отрисовки.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Ok,
    Back,
}

impl Key {
    pub fn horizontal(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    // Тонкие кнопки и ползунки встроенных ScrollBar внутри ListView
    // принадлежат реализации скролла Slint, а не содержимому страницы.
    pub fn is_control(self) -> bool {
        self.w >= 16.0 && self.h >= 14.0
    }
    pub fn cx(self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn intersect(self, b: Self) -> Self {
        let x = self.x.max(b.x);
        let y = self.y.max(b.y);
        Self {
            x,
            y,
            w: (self.right().min(b.right()) - x).max(0.0),
            h: (self.bottom().min(b.bottom()) - y).max(0.0),
        }
    }

    pub fn distance(self, b: Self) -> f32 {
        (self.cx() - b.cx()).hypot(self.cy() - b.cy())
    }

    // Сначала идём по той же строке/колонке. Вниз из длинной строки трека
    // приоритет у следующей строки, а не у вложенной кнопки «ещё».
    pub fn score(self, b: Self, key: Key) -> Option<f32> {
        let dx = b.cx() - self.cx();
        let dy = b.cy() - self.cy();
        let (forward, side, span, depth) = match key {
            Key::Left | Key::Right => (
                if key == Key::Left { -dx } else { dx },
                dy.abs(),
                self.h + b.h,
                self.w + b.w,
            ),
            Key::Up | Key::Down => (
                if key == Key::Up { -dy } else { dy },
                dx.abs(),
                self.w + b.w,
                self.h + b.h,
            ),
            _ => return None,
        };
        if forward < 3.0 {
            return None;
        }
        let gap = (side - span / 2.0).max(0.0);
        if gap > forward && side > forward * 1.8 {
            return None;
        }
        // Если под курсором широкая строка, её центр может быть в сотнях
        // пикселей от него. Сохраняем приоритет строки перед дальними кнопками.
        let offset = side / (1.0 + side / 56.0);
        Some((forward - depth / 2.0).max(0.0) + forward * 0.25 + offset * 0.45 + gap * 3.0)
    }
}

// Сдвиг видимой области, достаточный для показа элемента вместе с обводкой.
// У высокой карточки достаточно показать верх, иначе фокус прыгает туда-сюда.
pub fn reveal(start: f32, end: f32, min: f32, max: f32) -> f32 {
    if end - start > max - min || start < min {
        start - min
    } else {
        (end - max).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32) -> Rect {
        Rect { x, y, w, h: 50.0 }
    }

    #[test]
    fn track_rows_and_nested_more_buttons() {
        let row = rect(100., 60., 800.);
        let more = rect(848., 60., 48.);
        let next = rect(100., 120., 800.);
        assert!(row.score(more, Key::Right).is_some());
        assert!(more.score(row, Key::Left).is_some());
        assert!(row.score(more, Key::Down).is_none());
        assert!(
            more.score(next, Key::Down).unwrap()
                > more.score(rect(848., 120., 48.), Key::Down).unwrap()
        );
        assert!(next.score(row, Key::Down).is_none());
    }

    #[test]
    fn grid_follows_column_and_ignores_wrong_direction() {
        let a = rect(140., 120., 120.);
        let b = rect(272., 120., 120.);
        let c = rect(272., 190., 120.);
        assert!(a.score(b, Key::Right).unwrap() < a.score(c, Key::Right).unwrap());
        assert!(a.score(b, Key::Left).is_none());
        assert!(a.score(c, Key::Down).unwrap() > b.score(c, Key::Down).unwrap());
    }

    #[test]
    fn settings_switch_before_presets() {
        let back = rect(112., 48., 48.);
        let enable = rect(108., 146., 1172.);
        let preset = rect(124., 214., 100.);
        assert!(back.score(enable, Key::Down).unwrap() < back.score(preset, Key::Down).unwrap());
    }

    #[test]
    fn exclude_internal_scrollbars() {
        assert!(!rect(1269., 84., 8.).is_control());
        assert!(!Rect {
            h: 8.,
            ..rect(0., 0., 100.)
        }
        .is_control());
        assert!(rect(1100., 84., 32.).is_control());
    }

    #[test]
    fn scroll_both_edges() {
        assert_eq!(reveal(10., 60., 16., 160.), -6.);
        assert_eq!(reveal(50., 150., 16., 160.), 0.);
        assert_eq!(reveal(150., 200., 16., 160.), 40.);
        assert_eq!(reveal(16., 350., 16., 160.), 0.);
    }
}
