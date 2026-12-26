// Системное имя, экран входа, «О приложении» и JNI используют один манифест.
fn manifest_value(attribute: &str) -> &'static str {
    include_str!("AndroidManifest.xml")
        .split_once(format!("{attribute}=\"").as_str())
        .and_then(|(_, rest)| rest.split_once('"'))
        .map(|(value, _)| value)
        .unwrap_or_else(|| panic!("В AndroidManifest.xml отсутствует {attribute}"))
}

fn main() {
    println!("cargo:rerun-if-changed=AndroidManifest.xml");
    println!(
        "cargo:rustc-env=APP_NAME={}",
        manifest_value("android:label")
    );
    println!("cargo:rustc-env=APP_PACKAGE={}", manifest_value("package"));
    println!(
        "cargo:rustc-env=TV_VERSION={}",
        manifest_value("android:versionName")
    );
    if std::env::var("TARGET").as_deref() == Ok("armv7-linux-androideabi") {
        // Without Skia the linker can discard the C++ runtime before seeing
        // Oboe's symbols. Record it in DT_NEEDED and fail on unresolved symbols.
        println!("cargo:rustc-link-arg=-Wl,--no-as-needed,-lc++_shared,--as-needed,-z,defs");
    }
    slint_build::compile("ui/app.slint").unwrap();
}
