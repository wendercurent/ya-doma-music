"""Проверка D-pad на эмуляторе 1280×720 (mdpi) с отдельным APK -TvPreview."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time
from xml.etree import ElementTree


MANIFEST = Path(__file__).resolve().parents[1] / "AndroidManifest.xml"
PACKAGE = ElementTree.parse(MANIFEST).getroot().attrib["package"] + ".preview"
KEYS = {"U": 19, "D": 20, "L": 21, "R": 22, "O": 23, "B": 4}
sdk = os.getenv("ANDROID_HOME")
adb = str(Path(sdk) / "platform-tools" / "adb") if sdk else "adb"


def shell(*cmd):
    return subprocess.check_output([adb, "-s", serial, "shell", *cmd], timeout=25).decode().strip()


def read_state():
    try:
        data = shell("run-as", PACKAGE, "cat", "files/tv-state.json")
        return json.loads(data)
    except (subprocess.CalledProcessError, json.JSONDecodeError):
        return {}


def step(keys, view, check=lambda s: True):
    if keys:
        if PACKAGE + "/" not in shell("dumpsys", "window", "|", "grep", "mCurrentFocus"):
            raise RuntimeError("Эмулятор передал фокус другому окну")
        shell("input", "keyevent", *(str(KEYS[key]) for key in keys))
        time.sleep(0.3)
    until = time.monotonic() + 12
    while True:
        s = read_state()
        if s.get("view") == view and s["focus"][2] > 0 and check(s):
            print(keys or "start", view, [round(v) for v in s["focus"]], s["hint"])
            return s
        if time.monotonic() > until:
            raise AssertionError((keys, view, s))
        time.sleep(0.15)


def reopen_settings(previous):
    # Slint создаёт страницу заново. Сравниваем сам пункт, положение и прокрутку.
    step("B", "profile-1", lambda s: s["hint"] == "Настройки")
    step("O", "profile-2", lambda s: (
        s["target"] == previous["target"]
        and s["focus"] == previous["focus"]
        and s["settings_scroll"] == previous["settings_scroll"]
    ))


def launch(*, wait_for_focus=True):
    shell("am", "start", "-S", "-W", "-n", PACKAGE + "/android.app.NativeActivity")
    # При холодном старте файл может принадлежать старому процессу, а новое
    # окно уже рисует рамку до того, как Android передал ему ввод с пульта.
    until = time.monotonic() + 35
    while True:
        pid = shell("pidof", PACKAGE)
        state = read_state()
        if pid and str(state.get("pid")) == pid and (not wait_for_focus or state["focus"][2] > 0):
            inputs = shell("dumpsys", "input")
            focused = inputs.partition("FocusedWindows:")[2].splitlines()[1:2]
            # Во время анимации открытия Android уже сообщает фокус, хотя
            # события ещё может принимать заставка предыдущего окна.
            windows = [line for line in inputs.splitlines() if PACKAGE + "/" in line]
            visible = any(
                f"ownerPid={pid}," in line and "alpha=1.00" in line
                for line in windows
            )
            if visible and focused and PACKAGE + "/" in focused[0] and any(
                "status=NORMAL" in line and "responsive=true" in line for line in windows
            ):
                # Под нагрузкой эмулятор ещё завершает переход с заставки.
                time.sleep(2)
                break
        if time.monotonic() > until:
            raise RuntimeError("Тестовая сборка не сообщила о готовности")
        time.sleep(0.3)


def run():
    if len(sys.argv) != 2 or not sys.argv[1].startswith("emulator-"):
        sys.exit("Укажите серийный номер Android Emulator из adb devices")
    global serial
    serial = sys.argv[1]
    if not shell("pm", "path", PACKAGE):
        sys.exit("Установите сборку -TvPreview на эмулятор")
    shell("run-as", PACKAGE, "mkdir", "-p", "files")
    shell("run-as", PACKAGE, "touch", "files/show-welcome")
    try:
        shell("run-as", PACKAGE, "touch", "files/test-secrets")
        launch()
        step("", "login", lambda s: (
            s["target"] == "login-action" and not s["login_retry"] and s["login_qr"] > 0 and s["secrets_ok"]
        ))
        step("O", "login", lambda s: s["login_retry"])
        step("D", "login", lambda s: s["target"] == "updates")
        step("O", "login", lambda s: s["update_checked"])
        step("U", "login", lambda s: s["target"] == "login-action")
        # У приставок с прошивкой для планшета режим ТВ включается первой стрелкой.
        shell("run-as", PACKAGE, "touch", "files/tablet-mode", "files/test-logout")
        launch(wait_for_focus=False)
        assert not read_state()["tv_active"]
        step("D", "login", lambda s: s["tv_active"] and s["login_qr"] > 0 and s["secrets_ok"])
    finally:
        shell("run-as", PACKAGE, "rm", "-f", "files/show-welcome", "files/tablet-mode",
              "files/test-secrets", "files/test-logout")

    # Уведомление не должно перехватывать ОК или появляться повторно при возврате.
    shell("run-as", PACKAGE, "touch", "files/show-update")
    try:
        launch()
        start = step("", "wave", lambda s: s["update_visible"] and s["target"] == "play")
        step("O", "wave", lambda s: s["playing"] and s["update_visible"])
        time.sleep(10)
        step("", "wave", lambda s: not s["update_visible"] and s["focus"] == start["focus"])
        step("RO", "player", lambda s: not s["update_visible"])
        step("B", "wave", lambda s: not s["update_visible"])
    finally:
        shell("run-as", PACKAGE, "rm", "-f", "files/show-update")

    launch()
    step("", "wave", lambda s: not s["playing"])
    step("O", "wave", lambda s: s["playing"])
    step("R", "wave", lambda s: "плеер" in s["hint"])
    step("O", "player", lambda s: s["target"] == "play")
    step("D", "player", lambda s: s["target"] == "toggle-lyrics")
    step("U", "player", lambda s: s["target"] == "play")
    step("U", "player", lambda s: "10" in s["hint"])
    step("R", "player", lambda s: abs(0.35 - s["progress"]) < 0.001)
    step("B", "wave", lambda s: "плеер" in s["hint"])
    old = step("D", "wave")
    step("R", "wave", lambda s: s["wheel"] < old["wheel"])
    step("O", "wave", lambda s: s["title"].startswith("Волна"))
    step("U", "wave", lambda s: s["hint"] == "Поиск")
    step("O", "page-5", lambda s: "запрос" in s["hint"])
    step("O", "page-5", lambda s: s["editing"])
    shell("input", "text", "abc")
    step("", "page-5", lambda s: s["query"] == "abc")
    step("D", "page-5", lambda s: not s["editing"])
    step("O", "page-5", lambda s: s["title"] == "Подборка 1")
    step("R" * 11, "page-5")
    step("O", "page-5", lambda s: s["title"] == "Подборка 12")
    # С правого края ряда выбирается «Ещё». Влево возвращает строку.
    step("DL", "page-5", lambda s: s["focus"][2] > 500)
    step("DDDDD", "page-5", lambda s: s["scroll"] < 0)
    step("O", "page-5", lambda s: s["title"] == "Композиция 6")
    row = step("R", "page-5", lambda s: s["hint"] == "Меню трека")
    step("O", "track", lambda s: s["focus"][2] <= 520)
    step("D", "track", lambda s: s["focus"][2] == 96)
    step("B", "page-5", lambda s: row["focus"] == s["focus"])
    step("B", "wave", lambda s: s["hint"] == "Поиск")
    step("LL", "wave", lambda s: s["focus"][0] < 10)
    step("DDDO", "page-3")
    # Из нижней вкладки можно перейти в мини-плеер без прокрутки всей коллекции.
    step("L", "page-3", lambda s: s["target"] == "tab-selected")
    step("D", "page-3", lambda s: s["target"] == "open-player")
    step("O", "player")
    step("B", "page-3", lambda s: s["target"] == "open-player")
    step("LR", "page-3", lambda s: s["focus"][0] >= 100)
    step("U", "page-3", lambda s: s["hint"] == "Профиль")
    step("O", "profile-1", lambda s: s["hint"] == "Настройки")
    step("O", "profile-2")
    row = step("DDD", "profile-2", lambda s: s["focus_style"] == 0 and s["target"] == "focus-style")
    for style in (1, 2, 3, 0):
        step("O", "profile-2", lambda s: s["focus_style"] == style and s["focus"] == row["focus"])
    # После прокрутки вниз возвращаемся вверх к рамке. Раньше при повторном
    # открытии на её месте оказывалась строка «Качество звука».
    theme = step("DDDR", "profile-2", lambda s: s["target"] == "theme-2" and s["settings_scroll"] < 0)
    reopen_settings(theme)
    step("LDDDD", "profile-2", lambda s: s["target"] == "updates")
    step("O", "profile-2", lambda s: s["update_checked"])
    step("DO", "profile-2", lambda s: s["target"] == "auto-updates" and s["auto_updates"])
    step("OU", "profile-2", lambda s: s["target"] == "updates" and not s["auto_updates"])
    step("UUUUU", "profile-2", lambda s: s["target"] == "kids")
    # У заголовка «Детский контент» фокус не должен уйти на стрелку «Назад».
    step("U", "profile-2", lambda s: s["target"] == "less-ai")
    scrolled = step("U", "profile-2", lambda s: (
        s["target"] == "focus-style" and s["settings_scroll"] < 0 and s["focus"][1] < row["focus"][1]
    ))
    reopen_settings(scrolled)
    step("O", "profile-2", lambda s: s["target"] == "focus-style" and s["focus_style"] == 1)
    step("OOO", "profile-2", lambda s: s["focus_style"] == 0)
    step("UO", "profile-4")
    step("DO", "profile-4", lambda s: s["eq"])
    step("DDO", "profile-4", lambda s: s["adjusting"])
    step("U", "profile-4", lambda s: s["gain"] == 1)
    step("B", "profile-4", lambda s: not s["adjusting"])
    step("B", "profile-2", lambda s: s["target"] == "equalizer")
    step("U", "profile-2", lambda s: s["target"] == "sound-quality")
    step("U", "profile-2", lambda s: s["target"] == "back")
    step("BBB", "wave")
    step("RRO", "player", lambda s: "10" in s["hint"])
    step("DDDD", "player", lambda s: s["hint"] == "Таймер сна")
    step("O", "timer")
    step("D", "timer", lambda s: "мин" in s["hint"])
    step("RRDD", "timer", lambda s: s["focus"][3] == 47)
    step("B", "player")
    step("RO", "quality")
    # Последний пункт «Экономичное» имеет высоту 70 dp.
    step("DDD", "quality", lambda s: s["focus"][3] == 70)
    step("B", "player")
    step("UUUUUUURR", "player", lambda s: s["hint"] == "Очередь")
    # Текущая композиция занимает отдельную строку над первым пунктом.
    step("O", "queue", lambda s: s["focus"][1] >= s["focus"][3] + 48)
    step("DDDDDO", "player", lambda s: s["title"] == "В очереди 6")
    step("LO", "devices")
    step("B", "player")
    step("LDDDD", "player", lambda s: s["hint"] == "Текст трека")
    step("O", "player", lambda s: s["target"] == "expand-lyrics")
    step("O", "lyrics", lambda s: s["target"] == "collapse-lyrics")
    step("DD", "lyrics", lambda s: s["target"] == "collapse-lyrics")
    step("R", "lyrics", lambda s: s["target"] == "open-queue")
    step("O", "queue")
    step("B", "lyrics", lambda s: s["target"] == "open-queue")
    step("LO", "devices")
    step("B", "lyrics", lambda s: s["target"] == "open-devices")
    step("D", "lyrics", lambda s: s["target"] == "collapse-lyrics")
    step("L", "lyrics", lambda s: s["target"] == "open-devices")
    step("D", "lyrics", lambda s: s["target"] == "collapse-lyrics")
    step("B", "player", lambda s: s["target"] == "expand-lyrics")
    step("R", "player", lambda s: s["target"] == "toggle-lyrics")
    step("OU", "player", lambda s: s["target"] == "play")
    # Вход может истечь на любой глубине. Пульт должен сразу управлять входом.
    step("DO", "player", lambda s: s["target"] == "expand-lyrics")
    step("O", "lyrics", lambda s: s["target"] == "collapse-lyrics")
    shell("run-as", PACKAGE, "touch", "files/expire-login")
    try:
        step("", "login", lambda s: s["target"] == "login-action" and s["login_qr"] > 0)
        step("D", "login", lambda s: s["target"] == "updates")
    finally:
        shell("run-as", PACKAGE, "rm", "-f", "files/expire-login")
    print("OK")


if __name__ == "__main__":
    run()
