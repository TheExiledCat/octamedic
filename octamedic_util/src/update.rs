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
}

impl Release {
    pub fn headline(&self) -> String {
        return format!("OctaMEDIC {} is out.", self.version);
    }

    pub fn announcement(&self) -> String {
        return format!("{} {}", self.headline(), self.url);
    }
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

    #[test]
    fn a_response_without_a_release_gives_nothing() {
        assert_eq!(parse_release(r#"{"message": "Not Found"}"#), None);
        assert_eq!(parse_release(""), None);
    }
}
