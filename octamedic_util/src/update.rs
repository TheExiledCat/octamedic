use std::{fmt, process::Command};

const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/TheExiledCat/octamedic/releases/latest";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.trim().trim_start_matches('v').split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        return Some(Self {
            major,
            minor,
            patch,
        });
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        return write!(f, "{}.{}.{}", self.major, self.minor, self.patch);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub url: String,
    pub assets: Vec<String>,
}

impl Release {
    pub fn headline(&self) -> String {
        return format!("OctaMEDIC {} is out.", self.version);
    }

    pub fn download_url(&self, program: &str) -> Option<String> {
        return self.download_url_for(program, &current_target()?);
    }

    pub fn download_url_for(&self, program: &str, target: &str) -> Option<String> {
        let prefix = format!("octamedic-{program}-v");
        let suffix = format!("-{target}.zip");
        return self
            .assets
            .iter()
            .find(|asset| {
                let name = asset.rsplit('/').next().unwrap_or("");
                name.starts_with(&prefix) && name.ends_with(&suffix)
            })
            .cloned();
    }

    pub fn announcement(&self) -> String {
        return format!("{} {}", self.headline(), self.url);
    }
}

pub fn current_target() -> Option<String> {
    return target_for(std::env::consts::ARCH, std::env::consts::OS);
}

pub fn target_for(arch: &str, os: &str) -> Option<String> {
    let arch = match arch {
        "x86_64" | "aarch64" => arch,
        _ => return None,
    };
    let system = match os {
        "windows" => "pc-windows-msvc",
        "macos" => "apple-darwin",
        "linux" => "unknown-linux-gnu",
        _ => return None,
    };
    return Some(format!("{arch}-{system}"));
}

fn json_strings(json: &str, key: &str) -> Vec<String> {
    let marker = format!("\"{key}\"");
    let mut found = Vec::new();
    let mut rest = json;
    while let Some(at) = rest.find(&marker) {
        rest = &rest[at..];
        if let Some(value) = json_string(rest, key) {
            found.push(value);
        }
        rest = &rest[marker.len()..];
    }
    return found;
}

fn json_string(json: &str, key: &str) -> Option<String> {
    let marker = format!("\"{key}\"");
    let after_key = &json[json.find(&marker)? + marker.len()..];
    let after_colon = after_key.trim_start().strip_prefix(':')?.trim_start();
    let value = after_colon.strip_prefix('"')?;
    return Some(value[..value.find('"')?].to_owned());
}

pub fn parse_release(json: &str) -> Option<Release> {
    return Some(Release {
        version: Version::parse(&json_string(json, "tag_name")?)?,
        url: json_string(json, "html_url")?,
        assets: json_strings(json, "browser_download_url"),
    });
}

pub fn latest_release() -> Option<Release> {
    let mut command = Command::new("curl");
    command
        .args(["-fsSL", "--max-time", "5"])
        .args(["-H", "Accept: application/vnd.github+json"])
        .args(["-H", "User-Agent: octamedic"])
        .arg(LATEST_RELEASE_URL);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    return parse_release(&String::from_utf8_lossy(&output.stdout));
}

pub fn newer_release(current: &str) -> Option<Release> {
    let current = Version::parse(current)?;
    return latest_release().filter(|release| release.version > current);
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESPONSE: &str = r#"{"url": "https://api.github.com/x", "html_url": "https://github.com/TheExiledCat/octamedic/releases/tag/v0.2.0", "tag_name": "v0.2.0", "draft": false}"#;

    #[test]
    fn parses_versions_with_or_without_a_v() {
        assert_eq!(
            Version::parse("v0.1.2"),
            Some(Version {
                major: 0,
                minor: 1,
                patch: 2
            })
        );
        assert_eq!(Version::parse("0.1.2"), Version::parse("v0.1.2"));
        assert_eq!(Version::parse("0.1.2").unwrap().to_string(), "0.1.2");
    }

    #[test]
    fn rejects_versions_that_are_not_plain_numbers() {
        assert_eq!(Version::parse("0.1"), None);
        assert_eq!(Version::parse("0.1.2.3"), None);
        assert_eq!(Version::parse("0.1.2-beta"), None);
        assert_eq!(Version::parse("nightly"), None);
    }

    #[test]
    fn versions_order_by_number_not_text() {
        assert!(Version::parse("0.1.10") > Version::parse("0.1.9"));
        assert!(Version::parse("0.2.0") > Version::parse("0.1.99"));
        assert!(Version::parse("1.0.0") > Version::parse("0.99.99"));
    }

    #[test]
    fn reads_the_tag_and_the_page_from_a_response() {
        let release = parse_release(RESPONSE).unwrap();
        assert_eq!(release.version, Version::parse("0.2.0").unwrap());
        assert_eq!(
            release.url,
            "https://github.com/TheExiledCat/octamedic/releases/tag/v0.2.0"
        );
        assert_eq!(
            release.announcement(),
            "OctaMEDIC 0.2.0 is out. https://github.com/TheExiledCat/octamedic/releases/tag/v0.2.0"
        );
    }

    const BASE: &str = "https://github.com/TheExiledCat/octamedic/releases/download/v0.2.0/";

    fn with_assets() -> Release {
        let names = [
            "octamedic-cli-v0.2.0-x86_64-pc-windows-msvc.zip",
            "octamedic-gui-v0.2.0-x86_64-pc-windows-msvc.zip",
            "octamedic-gui-v0.2.0-aarch64-apple-darwin.zip",
            "octamedic-gui-v0.2.0-x86_64-unknown-linux-gnu.zip",
        ];
        let assets: Vec<String> = names
            .iter()
            .map(|name| format!(r#"{{"name": "{name}", "browser_download_url": "{BASE}{name}"}}"#))
            .collect();
        let json = format!(
            r#"{{"tag_name": "v0.2.0", "html_url": "https://github.com/x/y", "assets": [{}]}}"#,
            assets.join(", ")
        );
        return parse_release(&json).unwrap();
    }

    #[test]
    fn reads_every_asset_url() {
        let release = with_assets();
        assert_eq!(release.assets.len(), 4);
        assert_eq!(
            release.assets[1],
            format!("{BASE}octamedic-gui-v0.2.0-x86_64-pc-windows-msvc.zip")
        );
        assert!(parse_release(RESPONSE).unwrap().assets.is_empty());
    }

    #[test]
    fn picks_the_zip_for_the_program_and_target() {
        let release = with_assets();
        let gui = |target| release.download_url_for("gui", target);
        assert_eq!(
            gui("x86_64-pc-windows-msvc"),
            Some(format!(
                "{BASE}octamedic-gui-v0.2.0-x86_64-pc-windows-msvc.zip"
            ))
        );
        assert_eq!(
            gui("aarch64-apple-darwin"),
            Some(format!(
                "{BASE}octamedic-gui-v0.2.0-aarch64-apple-darwin.zip"
            ))
        );
        assert_eq!(
            release.download_url_for("cli", "x86_64-pc-windows-msvc"),
            Some(format!(
                "{BASE}octamedic-cli-v0.2.0-x86_64-pc-windows-msvc.zip"
            ))
        );
        assert_eq!(gui("aarch64-unknown-linux-gnu"), None);
    }

    #[test]
    fn maps_architecture_and_system_to_a_target() {
        assert_eq!(
            target_for("x86_64", "windows").as_deref(),
            Some("x86_64-pc-windows-msvc")
        );
        assert_eq!(
            target_for("aarch64", "macos").as_deref(),
            Some("aarch64-apple-darwin")
        );
        assert_eq!(
            target_for("x86_64", "linux").as_deref(),
            Some("x86_64-unknown-linux-gnu")
        );
        assert_eq!(target_for("riscv64", "linux"), None);
        assert_eq!(target_for("x86_64", "freebsd"), None);
    }

    #[test]
    fn a_response_without_a_release_gives_nothing() {
        assert_eq!(parse_release(r#"{"message": "Not Found"}"#), None);
        assert_eq!(parse_release(""), None);
    }
}
