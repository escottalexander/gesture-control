//! New versions: works out from GitHub's list of releases which one, if any, to offer this computer.
use serde_json::Value;

/// A released version, such as 0.8.0. Anything not written as three numbers isn't one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);
impl Version {
    pub fn parse(s: &str) -> Option<Version> {
        let mut parts = s.trim().split('.').map(|p| p.bytes().all(|b| b.is_ascii_digit()).then(|| p.parse().ok()).flatten());
        let v = Version(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(v)
    }
}
impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "{}.{}.{}", self.0, self.1, self.2) }
}

/// The file of a release made for one system, as GitHub lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct File { pub name: String, pub url: String, pub sha256: String, pub size: u64 }

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    pub file: File,
    /// What changed in each version since the one running, newest first.
    pub notes: Vec<(Version, String)>,
}

/// The release file's name after the version, for the system this was built for.
pub const SYSTEM: &str = if cfg!(target_os = "macos") { "macos.zip" } else if cfg!(target_os = "windows") { "windows-x64.zip" }
    else if cfg!(target_arch = "aarch64") { "linux-arm64.tar.gz" } else { "linux-x86_64.tar.gz" };

/// Nothing we've ever made comes near this.
const LARGEST: u64 = 1 << 30;

/// The newest release after `current` whose file for this system is there, complete and has a
/// checksum. `files` is where every file has to come from. An error means `list` isn't a list of releases.
pub fn offer(list: &str, current: Version, system: &str, files: &str) -> Result<Option<Release>, String> {
    let list: Value = serde_json::from_str(list).map_err(|_| "GitHub's answer made no sense")?;
    let mut newer: Vec<(Version, &Value)> = list.as_array().ok_or("GitHub's answer made no sense")?.iter()
        .filter(|r| r["draft"] == false && r["prerelease"] == false)
        .filter_map(|r| Some((Version::parse(r["tag_name"].as_str()?.strip_prefix('v')?)?, r)))
        .filter(|(v, _)| *v > current).collect();
    newer.sort_by(|a, b| b.0.cmp(&a.0));
    let Some((version, file)) = newer.iter().find_map(|(v, r)| Some((*v, file(r, *v, system, files)?))) else { return Ok(None) };
    let notes = newer.iter().filter(|(v, _)| *v <= version).map(|(v, r)| (*v, changes(r["body"].as_str().unwrap_or("")))).collect();
    Ok(Some(Release { version, file, notes }))
}

fn file(release: &Value, version: Version, system: &str, files: &str) -> Option<File> {
    let name = format!("Gesture-Control-{version}-{system}");
    let url = format!("{files}/v{version}/{name}");
    let a = release["assets"].as_array()?.iter().find(|a| a["name"] == name.as_str())?;
    // While a file is still being attached, GitHub lists it with another state.
    if a["state"] != "uploaded" || a["browser_download_url"] != url.as_str() { return None }
    let sha256 = a["digest"].as_str()?.strip_prefix("sha256:")?.to_lowercase();
    let size = a["size"].as_u64().filter(|s| (1..LARGEST).contains(s))?;
    (sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit())).then_some(File { name, url, sha256, size })
}

/// Release notes without the paragraphs on how to install, which the button makes pointless.
fn changes(body: &str) -> String {
    body.replace("\r\n", "\n").split("\n\n").filter(|p| !p.contains("brew ")).collect::<Vec<_>>().join("\n\n").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const FILES: &str = "https://github.com/escottalexander/gesture-control/releases/download";

    fn asset(v: &str, system: &str) -> Value {
        let name = format!("Gesture-Control-{v}-{system}");
        json!({"name": name, "state": "uploaded", "size": 5, "digest": format!("sha256:{}", "ab".repeat(32)), "browser_download_url": format!("{FILES}/v{v}/{name}")})
    }
    fn release(v: &str, assets: Vec<Value>) -> Value {
        json!({"tag_name": format!("v{v}"), "draft": false, "prerelease": false, "body": format!("New in {v}.\r\n\r\nMac: `brew upgrade` it."), "assets": assets})
    }
    fn offered(list: Vec<Value>, system: &str) -> Option<String> {
        offer(&json!(list).to_string(), Version(0, 8, 0), system, FILES).unwrap().map(|r| r.version.to_string())
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(Version::parse("0.10.0") > Version::parse("0.9.12"));
        for bad in ["", "1", "1.2", "1.2.3.4", "1.2.x", "1.2.3-beta", "+1.2.3", "1..3"] { assert_eq!(Version::parse(bad), None, "{bad}") }
    }
    #[test]
    fn only_newer_versions_are_offered() {
        let all = |v: &str| release(v, vec![asset(v, "macos.zip")]);
        assert_eq!(offered(vec![all("0.7.0"), all("0.8.0")], "macos.zip"), None);
        assert_eq!(offered(vec![all("0.9.0"), all("0.10.0"), all("0.8.1")], "macos.zip").as_deref(), Some("0.10.0"));
        assert_eq!(offered(vec![], "macos.zip"), None);
    }
    #[test]
    fn a_release_waits_for_its_file() {
        // The Mac file came first: the others still get the version before, which is complete.
        let list = vec![release("0.9.0", vec![asset("0.9.0", "macos.zip")]), release("0.8.1", vec![asset("0.8.1", "macos.zip"), asset("0.8.1", "windows-x64.zip")])];
        assert_eq!(offered(list.clone(), "macos.zip").as_deref(), Some("0.9.0"));
        assert_eq!(offered(list.clone(), "windows-x64.zip").as_deref(), Some("0.8.1"));
        assert_eq!(offered(list, "linux-arm64.tar.gz"), None);
        for (key, value) in [("state", json!("starter")), ("digest", Value::Null), ("digest", json!("md5:12")), ("size", json!(0)),
                             ("browser_download_url", json!("https://example.com/Gesture-Control-0.9.0-macos.zip"))] {
            let mut a = asset("0.9.0", "macos.zip");
            a[key] = value;
            assert_eq!(offered(vec![release("0.9.0", vec![a])], "macos.zip"), None, "{key}");
        }
    }
    #[test]
    fn drafts_tests_and_other_tags_are_left_out() {
        for (key, value) in [("draft", json!(true)), ("prerelease", json!(true)), ("tag_name", json!("nightly")), ("tag_name", json!("v0.9"))] {
            let mut r = release("0.9.0", vec![asset("0.9.0", "macos.zip")]);
            r[key] = value;
            assert_eq!(offered(vec![r], "macos.zip"), None, "{key}");
        }
    }
    #[test]
    fn notes_cover_every_version_since() {
        let list = json!([release("0.9.0", vec![asset("0.9.0", "macos.zip")]), release("0.8.1", vec![]), release("0.8.0", vec![]), release("0.10.0", vec![])]);
        let r = offer(&list.to_string(), Version(0, 8, 0), "macos.zip", FILES).unwrap().unwrap();
        assert_eq!(r.notes, [(Version(0, 9, 0), "New in 0.9.0.".into()), (Version(0, 8, 1), "New in 0.8.1.".into())]);
    }
    #[test]
    fn nonsense_is_an_error() {
        for bad in ["", "<html>", "{\"message\": \"rate limit\"}"] { assert!(offer(bad, Version(0, 8, 0), "macos.zip", FILES).is_err()) }
    }
}
