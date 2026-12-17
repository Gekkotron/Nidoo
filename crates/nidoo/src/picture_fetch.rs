//! Fetching the picture URL of a camera or image entity. The URL comes from the broker,
//! where any login may write it, so the fetch refuses the hub's own host (loopback),
//! link-local (cloud metadata), unspecified, multicast and broadcast addresses, dials the
//! address it checked, follows no redirect and keeps only `image/*` replies. IPv6 forms
//! that carry an IPv4 address (mapped, NAT64, 6to4, Teredo) are judged by that address, and
//! the hub's own HTTP port is refused on any local address. Private ranges stay reachable on
//! purpose: LAN cameras live there, so a blind GET into the LAN remains possible. The
//! configured Frigate origin is trusted as is: it may well be on `localhost`.

use std::net::{IpAddr, SocketAddr};

/// Where a picture fetch goes: the URL and, unless it is on the Frigate origin (empty
/// then), the checked addresses it may connect to, tried in order.
#[derive(Debug)]
pub struct Target {
    pub url: url::Url,
    pub pins: Vec<SocketAddr>,
}

/// The IPv4 address an IPv6 address carries, when it is one of the forms a gateway turns
/// back into IPv4 traffic: IPv4-mapped, IPv4-compatible, NAT64 (`64:ff9b::/96`), 6to4
/// (`2002::/16`) or the Teredo client (`2001::/32`).
fn embedded_v4(v6: std::net::Ipv6Addr) -> Option<std::net::Ipv4Addr> {
    use std::net::Ipv4Addr;
    let s = v6.segments();
    let low = |a: u16, b: u16| Ipv4Addr::new((a >> 8) as u8, a as u8, (b >> 8) as u8, b as u8);
    if let Some(v4) = v6.to_ipv4_mapped() {
        return Some(v4);
    }
    if v6.is_unspecified() || v6.is_loopback() {
        return None;
    }
    if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return Some(low(s[6], s[7]));
    }
    if s[0] == 0x2002 {
        return Some(low(s[1], s[2]));
    }
    if s[0] == 0x2001 && s[1] == 0 {
        return Some(low(!s[6], !s[7]));
    }
    v6.to_ipv4()
}

/// Whether the hub must never fetch a picture from `ip`.
pub fn blocked(ip: IpAddr) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => embedded_v4(v6).map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    };
    match ip {
        IpAddr::V4(v4) => {
            v4.octets()[0] == 0
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast()
        }
        IpAddr::V6(v6) => {
            v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xffc0) == 0xfe80
                // The local-use NAT64 prefix `64:ff9b:1::/48` hides the IPv4 address
                // behind a prefix-length-dependent layout: refuse it whole.
                || v6.segments()[..3] == [0x64, 0xff9b, 1]
        }
    }
}

/// The port the hub's own HTTP server listens on, once it is bound; 0 before.
static OWN_PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

/// Records the port of the hub's own HTTP server, so a picture URL cannot loop back to it
/// through one of the machine's LAN addresses.
pub fn set_own_port(port: u16) {
    OWN_PORT.store(port, std::sync::atomic::Ordering::Relaxed);
}

/// Whether `ip` is an address of this machine: only a local address can be bound.
fn is_local(ip: IpAddr) -> bool {
    std::net::UdpSocket::bind(SocketAddr::new(ip, 0)).is_ok()
}

/// Whether `addr` is the hub's own HTTP server, reached through a local address, or
/// through an IPv6 form that carries one (a NAT64 gateway turns it back into that address).
fn refuses_self(addr: SocketAddr, own: u16) -> bool {
    let carried = |ip: IpAddr| match ip {
        IpAddr::V6(v6) => embedded_v4(v6).is_some_and(|v4| is_local(v4.into())),
        IpAddr::V4(_) => false,
    };
    own != 0 && addr.port() == own && (is_local(addr.ip()) || carried(addr.ip()))
}

/// Runs `fut` for at most `limit`.
async fn with_deadline<T>(
    limit: std::time::Duration,
    fut: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::time::timeout(limit, fut)
        .await
        .map_err(|_| "timed out".to_owned())?
}

/// Whether `content_type` names an image.
pub fn is_image(content_type: &str) -> bool {
    content_type
        .trim()
        .get(..6)
        .is_some_and(|p| p.eq_ignore_ascii_case("image/"))
}

/// Checks `url` and resolves its host once: only `http` and `https`, and no address
/// [`blocked`] among the answers, unless the URL is on `frigate_origin`.
pub async fn target(url: &str, frigate_origin: Option<&str>) -> Result<Target, String> {
    let parsed = url::Url::parse(url).map_err(|err| err.to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("scheme {} is not http or https", parsed.scheme()));
    }
    if frigate_origin.is_some() && crate::media::origin_of(url).as_deref() == frigate_origin {
        return Ok(Target {
            url: parsed,
            pins: Vec::new(),
        });
    }
    let port = parsed.port_or_known_default().ok_or("no port")?;
    let addrs: Vec<SocketAddr> = match parsed.host().ok_or("no host")? {
        url::Host::Ipv4(v4) => vec![SocketAddr::new(v4.into(), port)],
        url::Host::Ipv6(v6) => vec![SocketAddr::new(v6.into(), port)],
        url::Host::Domain(name) => tokio::net::lookup_host((name, port))
            .await
            .map_err(|err| err.to_string())?
            .collect(),
    };
    if let Some(bad) = addrs.iter().find(|addr| blocked(addr.ip())) {
        return Err(format!("address {} is not allowed", bad.ip()));
    }
    let own_port = OWN_PORT.load(std::sync::atomic::Ordering::Relaxed);
    if let Some(own) = addrs.iter().find(|addr| refuses_self(**addr, own_port)) {
        return Err(format!("address {own} is the hub itself"));
    }
    if addrs.is_empty() {
        return Err("host resolves to no address".to_owned());
    }
    Ok(Target {
        url: parsed,
        pins: addrs,
    })
}

/// Fetches the picture at `url` (see [`target`]): no proxy, no redirects, 10 s for the
/// lookup, the request and the body together, 2xx, an `image/*` reply of at most 5 MiB.
pub async fn fetch(
    url: &str,
    frigate_origin: Option<&str>,
) -> Result<(String, bytes::Bytes), String> {
    with_deadline(
        std::time::Duration::from_secs(10),
        fetch_inner(url, frigate_origin),
    )
    .await
}

async fn fetch_inner(
    url: &str,
    frigate_origin: Option<&str>,
) -> Result<(String, bytes::Bytes), String> {
    use crate::pictures::MAX_PICTURE_BYTES;
    let target = target(url, frigate_origin).await?;
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy();
    if let (false, Some(url::Host::Domain(name))) = (target.pins.is_empty(), target.url.host()) {
        builder = builder.resolve_to_addrs(name, &target.pins);
    }
    let client = builder.build().map_err(|err| err.to_string())?;
    let mut response = client
        .get(target.url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|err| err.to_string())?;
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .filter(|v| is_image(v))
        .ok_or("reply is not an image")?
        .to_owned();
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|err| err.to_string())? {
        if body.len() + chunk.len() > MAX_PICTURE_BYTES {
            return Err("picture over 5 MiB".to_owned());
        }
        body.extend_from_slice(&chunk);
    }
    Ok((content_type, bytes::Bytes::from(body)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().expect("ip")
    }

    #[test]
    fn blocked_ranges() {
        for s in [
            "0.0.0.0",
            "0.1.2.3",
            "127.0.0.1",
            "127.255.0.1",
            "169.254.169.254",
            "224.0.0.1",
            "239.1.1.1",
            "255.255.255.255",
            "::",
            "::1",
            "fe80::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            // NAT64 (well-known prefix), 6to4 and Teredo carrying a blocked IPv4 address.
            "64:ff9b::7f00:1",
            "64:ff9b::a9fe:a9fe",
            "2002:7f00:1::1",
            "2002:a9fe:a9fe::",
            "2001:0:4136:e378:8000:63bf:80ff:fffe",
        ] {
            assert!(blocked(ip(s)), "{s} should be blocked");
        }
        for s in [
            "192.168.1.20",
            "10.0.0.5",
            "172.17.0.2",
            "8.8.8.8",
            "fd00::1",
            "2001:db8::1",
            "::ffff:192.168.1.20",
            "64:ff9b::c0a8:114",
            "2002:c0a8:114::1",
            "2606:4700::1111",
        ] {
            assert!(!blocked(ip(s)), "{s} should be allowed");
        }
    }

    #[test]
    fn is_image_cases() {
        for s in ["image/jpeg", "IMAGE/PNG; charset=x", " image/webp"] {
            assert!(is_image(s), "{s:?} is an image");
        }
        for s in ["application/json", "text/html", "", "imag"] {
            assert!(!is_image(s), "{s:?} is not an image");
        }
    }

    #[tokio::test]
    async fn target_refuses() {
        for url in [
            "ftp://192.168.1.20/a.jpg",
            "file:///etc/passwd",
            "http:///x",
            "http://127.0.0.1/a.jpg",
            "http://[::1]/a.jpg",
            "http://[::ffff:127.0.0.1]/a.jpg",
            "http://169.254.169.254/latest/meta-data",
            "http://localhost:5000/a.jpg",
            "nope",
        ] {
            assert!(target(url, None).await.is_err(), "{url} should be refused");
        }
    }

    #[test]
    fn blocked_local_use_nat64_prefix() {
        assert!(blocked(ip("64:ff9b:1::1")));
        assert!(blocked(ip("64:ff9b:1:ffff::1")));
    }

    #[tokio::test]
    async fn target_refuses_its_own_listener_on_a_local_address() {
        // Only an address the machine owns can be bound; loopback stands in for the LAN IP.
        let own = std::net::UdpSocket::bind("127.0.0.1:0").expect("bind");
        assert!(is_local(own.local_addr().expect("addr").ip()));
        assert!(!is_local(ip("203.0.113.9")));
        assert!(refuses_self(SocketAddr::new(ip("127.0.0.1"), 48123), 48123));
        assert!(!refuses_self(
            SocketAddr::new(ip("127.0.0.1"), 48124),
            48123
        ));
        assert!(!refuses_self(
            SocketAddr::new(ip("203.0.113.9"), 48123),
            48123
        ));
        assert!(!refuses_self(SocketAddr::new(ip("127.0.0.1"), 48123), 0));
    }

    #[test]
    fn refuses_self_judges_an_embedded_ipv4_address() {
        // A NAT64 gateway turns `64:ff9b::<hub IPv4>` back into the hub's own address;
        // loopback stands in for the hub's LAN IPv4 address.
        for s in [
            "64:ff9b::7f00:1",
            "2002:7f00:1::1",
            "2001:0:4136:e378:8000:63bf:80ff:fffe",
        ] {
            assert!(
                refuses_self(SocketAddr::new(ip(s), 48123), 48123),
                "{s} carries a local address"
            );
            assert!(!refuses_self(SocketAddr::new(ip(s), 48124), 48123));
        }
        assert!(!refuses_self(
            SocketAddr::new(ip("64:ff9b::cb00:7109"), 48123),
            48123
        ));
    }

    #[tokio::test]
    async fn fetch_times_out_a_slow_lookup_with_the_request() {
        let result = with_deadline(
            std::time::Duration::from_millis(50),
            std::future::pending::<Result<(), String>>(),
        )
        .await;
        assert_eq!(result.unwrap_err(), "timed out");
    }

    #[tokio::test]
    async fn target_allows_lan() {
        let target = target("http://192.168.1.20:8080/a.jpg", None)
            .await
            .expect("LAN camera");
        assert_eq!(
            target.pins,
            vec!["192.168.1.20:8080".parse().expect("addr")]
        );
    }

    #[tokio::test]
    async fn target_allows_the_frigate_origin_on_loopback() {
        let url = "http://127.0.0.1:5000/api/x.jpg";
        let target = target(url, Some("http://127.0.0.1:5000"))
            .await
            .expect("Frigate origin");
        assert!(target.pins.is_empty());
        assert!(
            super::target(url, Some("http://127.0.0.1:5001"))
                .await
                .is_err()
        );
    }
}
