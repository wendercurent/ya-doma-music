"""Проверка содержимого готовых APK без эмулятора и аккаунта."""

from pathlib import Path
import struct
import sys
from xml.etree import ElementTree
from zipfile import ZipFile


ANDROID = "{http://schemas.android.com/apk/res/android}"
MANIFEST = ElementTree.parse(Path(__file__).resolve().parents[1] / "AndroidManifest.xml")
PACKAGE = MANIFEST.getroot().attrib["package"]
LABEL = MANIFEST.find("application").attrib[ANDROID + "label"]
VERSION = MANIFEST.getroot().attrib[ANDROID + "versionName"]
ABIS = {"arm64-v8a": (2, 183), "armeabi-v7a": (1, 40), "x86_64": (2, 62)}


def check(path):
    abi = path.stem.removeprefix("ya-doma-music-")
    elf_class, machine = ABIS[abi]
    with ZipFile(path) as apk:
        names = apk.namelist()
        manifest = apk.read("AndroidManifest.xml")
        for value in (PACKAGE, LABEL, VERSION, PACKAGE + ".MediaService",
                      "android.intent.category.LEANBACK_LAUNCHER", "android.permission.REQUEST_INSTALL_PACKAGES"):
            if value.encode("utf-16le") not in manifest:
                raise ValueError(f"AndroidManifest.xml: {value}")

        expected = {f"lib/{abi}/{lib}" for lib in ("libyamusic.so", "libc++_shared.so")}
        if {name for name in names if name.endswith(".so")} != expected:
            raise ValueError(f"Unexpected libraries for {abi}")
        for lib in expected:
            with apk.open(lib) as file:
                header = file.read(20)
            if header[:5] != b"\x7fELF" + bytes([elf_class]) or struct.unpack_from("<H", header, 18)[0] != machine:
                raise ValueError(f"Wrong ABI in {lib}")

        dex = apk.read("classes.dex")
        native = apk.read(f"lib/{abi}/libyamusic.so")
        for cls in (PACKAGE + ".MediaService", PACKAGE + ".SystemBars", PACKAGE + ".UpdateInstaller", PACKAGE + ".SessionSecrets"):
            descriptor = "L" + cls.replace(".", "/") + ";"
            if descriptor.encode() not in dex or cls.encode() not in native:
                raise ValueError(f"JNI mismatch: {cls}")
        if any(value.encode() not in native for value in (LABEL, VERSION)):
            raise ValueError("Wrong name or version in the interface")

        apk.getinfo("res/mipmap-anydpi-v26/ic_launcher.xml")
        if not any(name.endswith("/tv_mark.png") for name in names):
            raise ValueError("Missing logo")
        banners = [name for name in names if name.endswith("/tv_banner.png")]
        sizes = sorted(struct.unpack_from(">II", apk.read(name), 16) for name in banners)
        if sizes != [(160, 90), (240, 135), (320, 180), (480, 270), (640, 360)]:
            raise ValueError(f"Banner sizes: {sizes}")
    print(f"OK  {path.name}  {LABEL}  {VERSION}  {PACKAGE}")


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit("python android/tests/tv_apk.py file.apk [file.apk ...]")
    for filename in sys.argv[1:]:
        check(Path(filename))
