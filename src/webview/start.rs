use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

type Servers = BTreeMap<u16, (&'static str, String)>;

fn listeners(text: &str, root: &Path, cwd: impl Fn(u64) -> Option<PathBuf>) -> Servers {
    let mut servers = Servers::new();
    let mut project = false;
    let mut name = "";
    let mut ipv6 = false;
    for field in text.split('\0').map(|s| s.trim_start_matches('\n')) {
        if let Some(pid) = field.strip_prefix('p') {
            project = pid
                .parse()
                .ok()
                .and_then(&cwd)
                .is_some_and(|path| path.starts_with(root));
            name = "";
            ipv6 = false;
        } else if let Some(command) = field.strip_prefix('c') {
            name = command;
        } else if field.starts_with('t') {
            ipv6 = field == "tIPv6";
        } else if project
            && let Some((addr, port)) = field.strip_prefix('n').and_then(|s| s.rsplit_once(':'))
        {
            let Ok(port @ 1..) = port.parse::<u16>() else {
                continue;
            };
            let host = match addr {
                "*" if ipv6 => "[::1]",
                "*" | "0.0.0.0" | "127.0.0.1" => "127.0.0.1",
                "[::]" | "[::1]" => "[::1]",
                _ => continue,
            };
            servers
                .entry(port)
                .or_insert_with(|| (host, name.to_owned()));
        }
    }
    servers
}

fn detect(folder: PathBuf) -> Option<Servers> {
    let root = folder.canonicalize().ok()?;
    if !root.is_dir() {
        return None;
    }
    let output = Command::new("/usr/sbin/lsof")
        .args(["-nP", "-iTCP", "-sTCP:LISTEN", "-F0pctn"])
        .output()
        .ok()?;
    if !output.status.success() && (!output.stderr.is_empty() || output.status.code() != Some(1)) {
        return None;
    }
    Some(listeners(
        &String::from_utf8_lossy(&output.stdout),
        &root,
        crate::process_cwd::read,
    ))
}

pub(super) fn page(folder: Option<PathBuf>, dark: bool) -> String {
    let servers = folder.map(detect);
    let scheme = if dark { "dark" } else { "light" };
    let mut html = format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>New tab</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<meta name="referrer" content="no-referrer">
<style>:root {{color-scheme:{scheme}}}"#
    );
    html.push_str(r#"
body{margin:0;background:Canvas;color:CanvasText;font:14px/1.5 -apple-system,system-ui,sans-serif}
main{width:min(88%,560px);margin:clamp(24px,12vh,104px) auto}
h1{font-size:24px;letter-spacing:-.6px;font-weight:600;margin:0}
p,small{opacity:.68}p{margin:6px 0 24px}
h2{font-size:13px;font-weight:600;margin:0 0 10px}
a{display:flex;align-items:center;gap:12px;padding:13px 15px;border-radius:10px;color:inherit;text-decoration:none;margin-bottom:6px;background:color-mix(in srgb,CanvasText 5%,Canvas)}
a:hover,a:focus-visible{background:color-mix(in srgb,LinkText 12%,Canvas)}
code{font:13px ui-monospace,monospace;overflow-wrap:anywhere}
small{margin-left:auto;max-width:40%;overflow:hidden;white-space:nowrap;text-overflow:ellipsis}
</style></head><body><main><h1>New tab</h1><p>Enter a URL in the address bar above.</p>"#);
    if let Some(result) = servers {
        html.push_str("<h2>Local servers in this workspace</h2>");
        match result {
            None => html.push_str("<p>Could not check local servers.</p>"),
            Some(list) if list.is_empty() => html.push_str("<p>No local servers found.</p>"),
            Some(list) => html.push_str(&links(list)),
        }
    }
    html.push_str("</main></body></html>");
    html
}

fn links(servers: Servers) -> String {
    let mut html = String::new();
    for (port, (host, command)) in servers {
        let label = command
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let scheme = if matches!(port, 443 | 8443) {
            "https"
        } else {
            "http"
        };
        let _ = write!(
            html,
            r#"<a href="{scheme}://{host}:{port}/"><code>{host}:{port}</code><small>{label}</small>↗</a>"#
        );
    }
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_project_listeners_and_loopback_links() {
        let data = "p1\0c<node>&\0\ntIPv4\0n*:5173\0\ntIPv6\0n[::1]:5173\0\ntIPv6\0n*:8443\0\nn192.168.0.9:8080\0\nn*:99999\0\np2\0n*:3000\0\np3\0n*:4000\0";
        let html = links(listeners(data, Path::new("/project"), |pid| match pid {
            1 => Some("/project/ui".into()),
            2 => Some("/project-copy".into()),
            _ => None,
        }));
        assert_eq!(html.matches("href=").count(), 2);
        assert!(html.contains("http://127.0.0.1:5173/"));
        assert!(html.contains("https://[::1]:8443/"));
        assert!(html.contains("&lt;node&gt;&amp;"));
        assert!(!html.contains("<node>"));
    }

    #[test]
    fn remote_page_skips_detection() {
        let html = page(None, true);
        assert!(html.contains("color-scheme:dark"));
        assert!(!html.contains("Local servers"));
        assert!(!html.contains("href="));
    }
}
