# Android TV на ARMv7

В `i-slint-backend-android-activity` находятся исходники одноимённого пакета Slint 1.19.1 с crates.io. Для 32-битной ARM-системы в Android-сборке добавлен вариант с FemtoVG и OpenGL ES 3. Контекст EGL и поверхность окна создаются в `gles.rs`, подключаются в `androidwindowadapter.rs` и освобождаются при закрытии нативного окна. На остальных архитектурах сохранён Skia. Изменения от 26 декабря 2026 года, GPL-3.0-only.

# Slint 1.19.1 с выделяемым текстом

`i-slint-core`, `i-slint-compiler` и `i-slint-renderer-skia` 1.19.1 с crates.io, подключены через `[patch.crates-io]` в `Cargo.toml` и `android/Cargo.toml`. Все отличия от оригинала — в `slint-1.19.1.patch`.

В Slint мышью выделяется только `StyledText`, но у него нет веса шрифта, многоточия и обычного клика, без которых не повторить вёрстку оригинала. Патч добавляет `StyledText`:

- `font-weight`, `letter-spacing`, `overflow`, `wrap` — как у `Text` (`wrap` по умолчанию `word-wrap`, как раньше);
- `clicked()` — клик без протяжки вне ссылки, с ним над текстом курсор-указатель;
- `has-hover`;
- некликабельный текст без протяжки пропускает движение мыши к `TouchArea` под ним, а не левые кнопки — всегда.

Компилятор неявно превращает `string` в `styled-text` как простой текст, без разметки.

В интерфейсе это компонент `Label` из `ui/widgets.slint`.

В `i-slint-renderer-skia` кадр без изменений отдаётся целиком, а не с пустой областью damage: на Wayland KWin не забирает такой буфер и не отпускает предыдущий, softbuffer ждёт его бесконечно, и окно перестаёт отвечать.

При обновлении Slint: скачать новые `i-slint-core`, `i-slint-compiler` и `i-slint-renderer-skia`, положить сюда и применить патч из этой папки:

```sh
patch -p0 < slint-1.19.1.patch
```
