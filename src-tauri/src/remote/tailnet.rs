//! Tailscale awareness for the phone remote, so Settings can show the address
//! that works away from home. Read-only: it looks at the network interfaces
//! and asks the `tailscale` CLI what `tailscale serve` proxies; it never
//! changes Tailscale's configuration.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

/// Tailscale hands out addresses from the CGNAT range 100.64.0.0/10.
pub fn is_tailnet_ip(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..128).contains(&o[1])
}

/// This PC's Tailscale IPv4, if it is connected to a tailnet.
pub fn tailnet_ipv4() -> Option<Ipv4Addr> {
    if_addrs::get_if_addrs().ok()?.into_iter().find_map(|i| match i.ip() {
        IpAddr::V4(v4) if !i.is_loopback() && is_tailnet_ip(v4) => Some(v4),
        _ => None,
    })
}

fn cli() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let p = PathBuf::from(r"C:\Program Files\Tailscale\tailscale.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    Some(PathBuf::from("tailscale"))
}

/// The https:// address `tailscale serve` publishes for our port, if any.
pub fn https_url_for_port(port: u16) -> Option<String> {
    let mut cmd = Command::new(cli()?);
    cmd.args(["serve", "status", "--json"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flash
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let v: Value = serde_json::from_slice(&out.stdout).ok()?;
    https_url_from_serve_status(&v, port)
}

/// Pure part of `https_url_for_port`: find a `Web` host whose handler proxies
/// to our port. Shape: `{"Web":{"pc.tailnet.ts.net:443":{"Handlers":{"/":
/// {"Proxy":"http://127.0.0.1:8080"}}}}}`.
pub fn https_url_from_serve_status(v: &Value, port: u16) -> Option<String> {
    let web = v.get("Web")?.as_object()?;
    let needle = format!(":{port}");
    for (hostport, site) in web {
        let handlers = site.get("Handlers").and_then(Value::as_object)?;
        let ours = handlers.values().any(|h| {
            h.get("Proxy")
                .and_then(Value::as_str)
                .is_some_and(|p| p.trim_end_matches('/').ends_with(&needle))
        });
        if ours {
            let host = hostport.strip_suffix(":443").unwrap_or(hostport);
            return Some(format!("https://{host}"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tailnet_range_is_100_64_slash_10() {
        assert!(is_tailnet_ip(Ipv4Addr::new(100, 110, 253, 94)));
        assert!(is_tailnet_ip(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(!is_tailnet_ip(Ipv4Addr::new(100, 128, 0, 1)));
        assert!(!is_tailnet_ip(Ipv4Addr::new(192, 168, 1, 12)));
    }

    #[test]
    fn finds_the_https_host_proxying_our_port() {
        let v = json!({
            "TCP": { "443": { "HTTPS": true } },
            "Web": { "ght.tail1234.ts.net:443": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:8080" } } } }
        });
        assert_eq!(https_url_from_serve_status(&v, 8080).as_deref(), Some("https://ght.tail1234.ts.net"));
        assert_eq!(https_url_from_serve_status(&v, 8090), None);
        let other_port = json!({ "Web": { "pc.ts.net:8443": { "Handlers": { "/": { "Proxy": "http://localhost:8080/" } } } } });
        assert_eq!(https_url_from_serve_status(&other_port, 8080).as_deref(), Some("https://pc.ts.net:8443"));
        assert_eq!(https_url_from_serve_status(&json!({}), 8080), None);
    }
}
