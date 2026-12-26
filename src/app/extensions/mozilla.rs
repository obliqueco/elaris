// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;
use std::io::Write;
use std::time::Duration;

use aws_lc_rs::digest::{SHA256, digest};
use reqwest::Url;
use serde::Deserialize;
use tempfile::TempPath;

const SEARCH: &str = "https://addons.mozilla.org/api/v5/addons/search/";
const UNAVAILABLE: &str = "Couldn’t reach Firefox Add-ons. Check your connection and try again.";
const INVALID: &str =
    "Couldn’t verify this extension against Mozilla’s listing. Nothing was installed.";
const SAVE_FAILED: &str = "Couldn’t save the extension. Check available disk space and try again.";

#[derive(Deserialize)]
pub(super) struct Listings {
    pub(super) next: Option<String>,
    pub(super) results: Vec<Addon>,
}

#[derive(Deserialize)]
pub(crate) struct Addon {
    #[serde(default)]
    icons: BTreeMap<String, String>,
    pub(crate) guid: String,
    name: Translations,
    summary: Option<Translations>,
    authors: Vec<Author>,
    ratings: Option<Ratings>,
    current_version: Version,
}

#[derive(Deserialize)]
struct Ratings {
    average: Option<f64>,
    count: Option<u64>,
}

#[derive(Deserialize)]
struct Author {
    name: String,
}

#[derive(Deserialize)]
struct Version {
    file: Package,
    version: String,
}

#[derive(Clone, Deserialize)]
pub(super) struct Package {
    status: String,
    url: String,
    hash: String,
}

type Translations = BTreeMap<String, Option<String>>;

fn localized(values: &Translations) -> Option<&str> {
    values
        .get("en-US")
        .and_then(Option::as_deref)
        .or_else(|| values.values().find_map(Option::as_deref))
}

impl Addon {
    pub(super) fn icon_url(&self) -> Option<(String, Url)> {
        let url = Url::parse(self.icons.get("64").or_else(|| self.icons.get("32"))?).ok()?;
        (url.origin() == Url::parse(SEARCH).unwrap().origin()
            && url.path().starts_with("/user-media/addon_icons/")
            && url.path().ends_with(".png"))
        .then(|| (self.guid.clone(), url))
    }

    pub(super) fn package(&self) -> Package {
        self.current_version.file.clone()
    }

    pub(super) fn is_public(&self) -> bool {
        self.current_version.file.status == "public"
    }

    pub(crate) fn name(&self) -> &str {
        localized(&self.name).unwrap_or(&self.guid)
    }

    pub(crate) fn summary(&self) -> &str {
        self.summary
            .as_ref()
            .and_then(localized)
            .unwrap_or_default()
    }

    pub(crate) fn author(&self) -> Option<&str> {
        self.authors.first().map(|author| author.name.as_str())
    }

    pub(crate) fn version(&self) -> &str {
        &self.current_version.version
    }

    pub(crate) fn rating(&self) -> Option<(f64, u64)> {
        let ratings = self.ratings.as_ref()?;
        let (average, count) = (ratings.average?, ratings.count?);
        (count > 0 && (1.0..=5.0).contains(&average)).then_some((average, count))
    }
}

pub(super) fn search(query: &str, page: usize) -> Result<Listings, &'static str> {
    let mut url = Url::parse(SEARCH).unwrap();
    let filter = if query.is_empty() {
        ("sort", "users")
    } else {
        ("q", query)
    };
    url.query_pairs_mut()
        .append_pair("app", "firefox")
        .append_pair("type", "extension")
        .append_pair("lang", "en-US")
        .append_pair("page_size", "12")
        .append_pair("page", &page.to_string())
        .append_pair(filter.0, filter.1);
    serde_json::from_slice(&fetch(url, 2 * 1024 * 1024)?)
        .map_err(|_| "Couldn’t read Mozilla’s catalog. Try again later.")
}

pub(super) fn download(file: Package) -> Result<TempPath, &'static str> {
    let url = Url::parse(&file.url).map_err(|_| INVALID)?;
    if url.origin() != Url::parse(SEARCH).unwrap().origin()
        || !url.path().starts_with("/firefox/downloads/file/")
        || !url.path().ends_with(".xpi")
        || file.status != "public"
    {
        return Err(INVALID);
    }
    let bytes = fetch(url, 64 * 1024 * 1024)?;
    stage(&bytes, &file.hash)
}

fn stage(bytes: &[u8], hash: &str) -> Result<TempPath, &'static str> {
    let checksum = digest(&SHA256, bytes);
    let hex: String = checksum
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if hash.strip_prefix("sha256:") != Some(hex.as_str()) {
        return Err(INVALID);
    }
    let mut file = tempfile::Builder::new()
        .suffix(".xpi")
        .tempfile()
        .map_err(|_| SAVE_FAILED)?;
    file.write_all(bytes).map_err(|_| SAVE_FAILED)?;
    Ok(file.into_temp_path())
}

fn runtime() -> Result<tokio::runtime::Runtime, &'static str> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| UNAVAILABLE)
}

fn client(seconds: u64) -> Result<reqwest::Client, &'static str> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(seconds))
        .user_agent(concat!("Elaris/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| UNAVAILABLE)
}

pub(super) fn icons(urls: Vec<(String, Url)>) -> Vec<(String, Vec<u8>)> {
    let Ok(runtime) = runtime() else {
        return Vec::new();
    };
    runtime.block_on(async {
        let Ok(client) = client(6) else {
            return Vec::new();
        };
        let mut jobs = tokio::task::JoinSet::new();
        for (id, url) in urls.into_iter().take(12) {
            let client = client.clone();
            jobs.spawn(async move {
                let bytes = get(&client, url, 128 * 1024).await.ok()?;
                bytes
                    .starts_with(b"\x89PNG\r\n\x1a\n")
                    .then_some((id, bytes))
            });
        }
        let mut icons = Vec::new();
        while let Some(result) = jobs.join_next().await {
            if let Ok(Some(icon)) = result {
                icons.push(icon);
            }
        }
        icons
    })
}

fn fetch(url: Url, limit: usize) -> Result<Vec<u8>, &'static str> {
    runtime()?.block_on(async { get(&client(45)?, url, limit).await })
}

async fn get(client: &reqwest::Client, url: Url, limit: usize) -> Result<Vec<u8>, &'static str> {
    let mut response = client.get(url).send().await.map_err(|_| UNAVAILABLE)?;
    if !response.status().is_success() {
        return Err("Firefox Add-ons couldn’t complete this request. Try again later.");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| UNAVAILABLE)? {
        if bytes.len() + chunk.len() > limit {
            return Err("Mozilla’s response exceeded the download limit.");
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_english_translations_fall_back_to_the_available_language() {
        let values = serde_json::from_str(r#"{"en-US":null,"fr":"Bonjour"}"#).unwrap();
        assert_eq!(localized(&values), Some("Bonjour"));
    }

    #[test]
    fn ratings_require_a_valid_score_and_at_least_one_vote() {
        let mut addon: Addon = serde_json::from_value(serde_json::json!({
            "guid":"reader", "name":{}, "authors":[],
            "current_version":{"version":"1","file":{"status":"public","url":"","hash":""}}
        }))
        .unwrap();
        assert_eq!(addon.rating(), None);
        for (average, count, expected) in [
            (4.85, 42, Some((4.85, 42))),
            (4.85, 0, None),
            (0.0, 10, None),
            (5.1, 10, None),
        ] {
            addon.ratings = Some(Ratings {
                average: Some(average),
                count: Some(count),
            });
            assert_eq!(addon.rating(), expected);
        }
    }

    #[test]
    fn staging_requires_the_exact_sha256_and_removes_the_file_on_drop() {
        let hash = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(stage(b"modified", hash).unwrap_err(), INVALID);
        let file = stage(b"abc", hash).unwrap();
        let path = file.to_path_buf();
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        drop(file);
        assert!(!path.exists());
    }

    #[test]
    fn only_mozilla_package_links_are_accepted() {
        for url in [
            "http://addons.mozilla.org/firefox/downloads/file/a.xpi",
            "https://addons.mozilla.org.example.org/firefox/downloads/file/a.xpi",
            "https://addons.mozilla.org/other/a.xpi",
        ] {
            let file = Package {
                status: "public".into(),
                url: url.into(),
                hash: String::new(),
            };
            assert_eq!(download(file).unwrap_err(), INVALID);
        }
    }
}
