use std::process::Command;

const GITHUB_PREFIX: &str = "https://github.com/";

pub fn is_github_url(url: &str) -> bool {
    let Some(path) = url.strip_prefix(GITHUB_PREFIX) else {
        return false;
    };
    return !path.is_empty()
        && path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._~/".contains(c));
}

pub fn open_url(url: &str) -> bool {
    if !is_github_url(url) {
        return false;
    }
    return browser_command(url).spawn().is_ok();
}

#[cfg(windows)]
fn browser_command(url: &str) -> Command {
    let mut command = Command::new("rundll32");
    command.args(["url.dll,FileProtocolHandler", url]);
    return command;
}

#[cfg(target_os = "macos")]
fn browser_command(url: &str) -> Command {
    let mut command = Command::new("open");
    command.arg(url);
    return command;
}

#[cfg(not(any(windows, target_os = "macos")))]
fn browser_command(url: &str) -> Command {
    let mut command = Command::new("xdg-open");
    command.arg(url);
    return command;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_release_pages() {
        assert!(is_github_url(
            "https://github.com/TheExiledCat/octamedic/releases/tag/v0.2.0"
        ));
    }

    #[test]
    fn rejects_other_hosts_and_shell_characters() {
        assert!(!is_github_url("http://github.com/TheExiledCat/octamedic"));
        assert!(!is_github_url("https://github.com.evil.com/x"));
        assert!(!is_github_url("https://example.com/"));
        assert!(!is_github_url("https://github.com/"));
        assert!(!is_github_url("https://github.com/a&calc.exe"));
        assert!(!is_github_url("https://github.com/a b"));
        assert!(!is_github_url("https://github.com/a\"b"));
        assert!(!is_github_url("file:///etc/passwd"));
    }

    #[test]
    fn does_not_open_what_it_rejects() {
        assert!(!open_url("https://example.com/"));
    }
}
