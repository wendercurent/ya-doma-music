//! Обновления TV. Мобильный клиент сравнивает три числа и игнорирует хвост -tv.N.
use reqwest::{blocking::Client, redirect, StatusCode};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    time::Duration,
};

const MAX_SIZE: u64 = 100 * 1024 * 1024;
const BAD_RELEASE: &str = "Не удалось проверить выпуск на GitHub";
const BAD_APK: &str = "APK повреждён. Повторите загрузку";
const NETWORK: &str = "Нет связи с GitHub. Повторите позже";
const WRITE: &str = "Не удалось записать APK. Проверьте свободное место";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    url: String,
    size: u64,
    digest: String,
}

pub struct Channel<'a> {
    pub repository: &'a str,
    pub version: &'a str,
    pub abi: &'a str,
}

fn version(s: &str) -> Option<[u32; 4]> {
    let (base, build) = s.split_once("-tv.")?;
    let mut parts = base.split('.');
    let number = |v: &str| {
        if v.is_empty() || v.len() > 8 || !v.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        v.parse().ok()
    };
    let v = [
        number(parts.next()?)?,
        number(parts.next()?)?,
        number(parts.next()?)?,
        number(build)?,
    ];
    parts.next().is_none().then_some(v)
}

impl Channel<'_> {
    fn parse(&self, json: &Value) -> Result<Option<Release>> {
        if json["draft"] != false || json["prerelease"] != false {
            return Err(BAD_RELEASE);
        }
        let tag = json["tag_name"].as_str().ok_or(BAD_RELEASE)?;
        let name = tag.strip_prefix('v').ok_or(BAD_RELEASE)?;
        if version(name).ok_or(BAD_RELEASE)? <= version(self.version).ok_or(BAD_RELEASE)? {
            return Ok(None);
        }
        let file = format!("ya-doma-music-{}.apk", self.abi);
        let url = format!("{}/releases/download/{tag}/{file}", self.repository);
        let mut matches = json["assets"]
            .as_array()
            .ok_or(BAD_RELEASE)?
            .iter()
            .filter(|a| a["name"] == file);
        let asset = matches
            .next()
            .ok_or("В выпуске нет APK для этого устройства")?;
        if matches.next().is_some()
            || asset["state"] != "uploaded"
            || asset["browser_download_url"] != url
        {
            return Err(BAD_RELEASE);
        }
        let size = asset["size"]
            .as_u64()
            .filter(|n| (1..=MAX_SIZE).contains(n))
            .ok_or(BAD_RELEASE)?;
        let digest = asset["digest"]
            .as_str()
            .and_then(|v| v.strip_prefix("sha256:"))
            .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or(BAD_RELEASE)?
            .to_ascii_lowercase();
        Ok(Some(Release {
            version: name.to_string(),
            url,
            size,
            digest,
        }))
    }

    pub fn latest(&self) -> Result<Option<Release>> {
        let repo = self
            .repository
            .strip_prefix("https://github.com/")
            .ok_or(BAD_RELEASE)?;
        let response = client(24)?
            .get(format!(
                "https://api.github.com/repos/{repo}/releases/latest"
            ))
            .header("Cache-Control", "no-cache")
            .header("Accept", "application/vnd.github+json")
            .send()
            .map_err(|_| NETWORK)?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::NOT_FOUND => return Err("Публичных выпусков пока нет"),
            StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
                return Err("GitHub ограничил запросы. Попробуйте позже")
            }
            _ => return Err(NETWORK),
        }
        let json =
            serde_json::from_reader(response.take(2 * 1024 * 1024)).map_err(|_| BAD_RELEASE)?;
        self.parse(&json)
    }

    /// Установщику передаётся только проверенный файл всё ещё опубликованного выпуска.
    pub fn download(&self, release: &Release, path: &Path, progress: impl FnMut(u8)) -> Result<()> {
        let response = client(180)?.get(&release.url).send().map_err(|_| NETWORK)?;
        if response.status() != StatusCode::OK
            || response.content_length().is_some_and(|n| n != release.size)
        {
            return Err(BAD_APK);
        }
        {
            let mut out = File::create(path).map_err(|_| WRITE)?;
            copy_verified(response, &mut out, release, progress)?;
            out.sync_all().map_err(|_| WRITE)?;
        }
        if self.latest()?.as_ref() != Some(release) {
            return Err("Выпуск изменился. Проверьте обновления ещё раз");
        }
        Ok(())
    }
}

fn client(timeout: u64) -> Result<Client> {
    Client::builder()
        .user_agent("YaDomaMusic-AndroidTV")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(timeout))
        .https_only(true)
        .redirect(redirect::Policy::custom(|a| {
            let url = a.url();
            if a.previous().len() < 5
                && url.scheme() == "https"
                && url.port_or_known_default() == Some(443)
                && matches!(
                    url.host_str(),
                    Some(
                        "github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                            | "github-releases.githubusercontent.com"
                    )
                )
            {
                a.follow()
            } else {
                a.stop()
            }
        }))
        .build()
        .map_err(|_| NETWORK)
}

fn copy_verified(
    mut input: impl Read,
    mut out: impl Write,
    release: &Release,
    mut progress: impl FnMut(u8),
) -> Result<()> {
    let mut sha = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0;
    let mut last = 0;
    loop {
        let n = input.read(&mut buf).map_err(|_| NETWORK)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > release.size {
            return Err(BAD_APK);
        }
        out.write_all(&buf[..n]).map_err(|_| WRITE)?;
        sha.update(&buf[..n]);
        let percent = (total * 100 / release.size) as u8;
        if percent != last {
            progress(percent);
            last = percent;
        }
    }
    if total != release.size || format!("{:x}", sha.finalize()) != release.digest {
        return Err(BAD_APK);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TV: Channel<'static> = Channel {
        repository: "https://github.com/wendercurent/ya-doma-music",
        version: "1.2.2-tv.7",
        abi: "armeabi-v7a",
    };

    fn example() -> Value {
        let asset = |abi: &str| {
            let name = format!("ya-doma-music-{abi}.apk");
            json!({"name":name, "state":"uploaded", "size":3,
                "browser_download_url":format!("{}/releases/download/v1.2.2-tv.10/{name}",TV.repository),
                "digest":format!("sha256:{:x}",Sha256::digest(b"abc"))})
        };
        json!({"tag_name":"v1.2.2-tv.10","draft":false,"prerelease":false,
            "assets":[asset("arm64-v8a"),asset("armeabi-v7a")]})
    }

    #[test]
    fn compare_tv_builds() {
        assert!(version("1.2.2-tv.10") > version("1.2.2-tv.9"));
        assert!(version("1.3.0-tv.1") > version("1.2.2-tv.99"));
        for s in [
            "1.2.2",
            "1.2.2-tv.7-beta",
            "1.2.2.4-tv.1",
            "1.2.2-tv../test",
        ] {
            assert_eq!(version(s), None);
        }
        for tag in ["v1.2.2-tv.7", "v1.2.1-tv.9"] {
            let mut j = example();
            j["tag_name"] = json!(tag);
            assert_eq!(TV.parse(&j), Ok(None));
        }
    }

    #[test]
    fn selected_asset_matches_installed_abi() {
        for abi in ["armeabi-v7a", "arm64-v8a"] {
            let tv = Channel { abi, ..TV };
            assert!(tv
                .parse(&example())
                .unwrap()
                .unwrap()
                .url
                .ends_with(&format!("-{abi}.apk")));
        }
        let tv = Channel {
            abi: "x86_64",
            ..TV
        };
        assert!(tv.parse(&example()).is_err());
    }

    #[test]
    fn rejects_untrusted_metadata() {
        for field in ["draft", "prerelease"] {
            let mut j = example();
            j[field] = json!(true);
            assert!(TV.parse(&j).is_err());
        }
        for (field, value) in [
            ("browser_download_url", json!("https://example.com/app.apk")),
            ("digest", json!("sha256:abc")),
            ("size", json!(0)),
            ("size", json!(MAX_SIZE + 1)),
            ("state", json!("new")),
        ] {
            let mut j = example();
            j["assets"][1][field] = value;
            assert!(TV.parse(&j).is_err());
        }
        let mut j = example();
        j["assets"][0] = j["assets"][1].clone();
        assert!(TV.parse(&j).is_err());
    }

    #[test]
    fn rejects_truncated_oversized_and_substituted_bytes() {
        let release = TV.parse(&example()).unwrap().unwrap();
        for bad in [b"ab".as_slice(), b"abcd", b"abz"] {
            assert!(copy_verified(bad, Vec::new(), &release, |_| {}).is_err());
        }
        let mut progress = Vec::new();
        let mut out = Vec::new();
        copy_verified(&b"abc"[..], &mut out, &release, |n| progress.push(n)).unwrap();
        assert_eq!(progress.last(), Some(&100));
        assert_eq!(&out, b"abc");
    }
}
