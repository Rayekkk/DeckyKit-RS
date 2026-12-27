// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//! The guarantees of dk::net, ported from shared/tests/test_dk_net.py, against a local HTTPS server.

use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};

use proptest::prelude::*;

use super::*;

const CA: &[u8] = include_bytes!("../../testdata/tls/ca.pem");
const OTHER_CA: &[u8] = include_bytes!("../../testdata/tls/other-ca.pem");
const CERT: &[u8] = include_bytes!("../../testdata/tls/server.pem");
const KEY: &[u8] = include_bytes!("../../testdata/tls/server-key.pem");

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&runtime, f)
}

fn roots(pem: &[u8]) -> Arc<ClientConfig> {
    let mut roots = RootCertStore::empty();
    for cert in CertificateDer::pem_slice_iter(pem) {
        roots.add(cert.unwrap()).unwrap();
    }
    config_with(roots)
}

/// What the server answers for a path: (head lines after the status line, body, then close early after this many
/// body bytes, delay before answering).
fn answer(path: &str) -> (String, Vec<u8>, Option<usize>, u64) {
    let ok = |body: &str| {
        (
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n", body.len()),
            body.as_bytes().to_vec(),
            None,
            0,
        )
    };
    match path {
        "/file" => ok("hello"),
        "/agent" => (String::new(), vec![], None, 0), // replaced below with the request's User-Agent
        "/echo-headers" => (String::new(), vec![], None, 0), // replaced below with the raw request headers
        "/to-same-headers" => (
            "HTTP/1.1 302 Found\r\nLocation: /echo-headers\r\nContent-Length: 0\r\n".into(),
            vec![],
            None,
            0,
        ),
        "/to-localhost-headers" => (String::new(), vec![], None, 0), // replaced below with port
        "/bounce-back-headers" => (String::new(), vec![], None, 0),  // replaced below with port
        "/bounce-start" => (String::new(), vec![], None, 0),         // replaced below with port
        "/missing" => (
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n".into(),
            vec![],
            None,
            0,
        ),
        "/large-header" => (
            "HTTP/1.1 200 OK\r\nContent-Length: 999999\r\n".into(),
            vec![],
            Some(0),
            0,
        ),
        "/large-body" => ("HTTP/1.1 200 OK\r\n".into(), vec![b'x'; 5000], None, 0),
        "/big" => (
            format!("HTTP/1.1 200 OK\r\nContent-Length: {BIG}\r\n"),
            vec![b'x'; BIG],
            None,
            0,
        ),
        "/short" => (
            "HTTP/1.1 200 OK\r\nContent-Length: 10\r\n".into(),
            b"12345".to_vec(),
            Some(5),
            0,
        ),
        "/slow" => (
            "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n".into(),
            b"late".to_vec(),
            None,
            3000,
        ),
        "/range" => (
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 1-3/5\r\nContent-Length: 3\r\n"
                .into(),
            b"ell".to_vec(),
            None,
            0,
        ),
        "/range-other" => (
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-2/5\r\nContent-Length: 3\r\n"
                .into(),
            b"hel".to_vec(),
            None,
            0,
        ),
        "/range-short" => (
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 1-3/5\r\n".into(),
            b"el".to_vec(),
            None,
            0,
        ),
        "/to-file" => (
            "HTTP/1.1 302 Found\r\nLocation: /file\r\nContent-Length: 0\r\n".into(),
            vec![],
            None,
            0,
        ),
        "/to-other" => (
            "HTTP/1.1 302 Found\r\nLocation: https://example.com/x\r\nContent-Length: 0\r\n".into(),
            vec![],
            None,
            0,
        ),
        "/to-echo-301" | "/to-echo-302" | "/to-echo-303" | "/to-echo-307" => (
            format!(
                "HTTP/1.1 {} Moved\r\nLocation: /echo-headers\r\nContent-Length: 0\r\n",
                &path[9..]
            ),
            vec![],
            None,
            0,
        ),
        "/loop" => (
            "HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\n".into(),
            vec![],
            None,
            0,
        ),
        _ => (
            "HTTP/1.1 500 Oops\r\nContent-Length: 0\r\n".into(),
            vec![],
            None,
            0,
        ),
    }
}

const BIG: usize = 8 << 20;

/// A local HTTPS server; the requests it saw: (path, user agent).
async fn server() -> (u16, std::rc::Rc<std::cell::RefCell<Vec<(String, String)>>>) {
    let certs: Vec<CertificateDer> = CertificateDer::pem_slice_iter(CERT)
        .map(Result::unwrap)
        .collect();
    let key = PrivateKeyDer::from_pem_slice(KEY).unwrap();
    let config = ServerConfig::builder_with_provider(Arc::new(rustls_graviola::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let log = seen.clone();
    tokio::task::spawn_local(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                return;
            };
            let acceptor = acceptor.clone();
            let log = log.clone();
            tokio::task::spawn_local(async move {
                let Ok(mut tls) = acceptor.accept(tcp).await else {
                    return;
                };
                let mut head = vec![];
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && tls.read(&mut byte).await.unwrap_or(0) == 1 {
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let agent = head
                    .lines()
                    .find_map(|l| {
                        l.strip_prefix("user-agent: ")
                            .or_else(|| l.strip_prefix("User-Agent: "))
                    })
                    .unwrap_or("")
                    .to_owned();
                log.borrow_mut().push((path.clone(), agent.clone()));
                let (mut status, mut body, cut, delay) = answer(&path);
                if path == "/agent" {
                    body = agent.into_bytes();
                    status = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n", body.len());
                } else if path == "/echo-headers" {
                    body = head.into_bytes();
                    status = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n", body.len());
                } else if path == "/to-localhost-headers" {
                    status = format!(
                        "HTTP/1.1 302 Found\r\nLocation: https://localhost:{port}/echo-headers\r\nContent-Length: 0\r\n"
                    );
                } else if path == "/bounce-start" {
                    status = format!(
                        "HTTP/1.1 302 Found\r\nLocation: https://localhost:{port}/bounce-back-headers\r\nContent-Length: 0\r\n"
                    );
                } else if path == "/bounce-back-headers" {
                    status = format!(
                        "HTTP/1.1 302 Found\r\nLocation: https://127.0.0.1:{port}/echo-headers\r\nContent-Length: 0\r\n"
                    );
                }
                tokio::time::sleep(Duration::from_millis(delay)).await;
                let _ = tls
                    .write_all(format!("{status}Connection: close\r\n\r\n").as_bytes())
                    .await;
                let _ = tls
                    .write_all(&body[..cut.unwrap_or(body.len()).min(body.len())])
                    .await;
                let _ = tls.shutdown().await;
            });
        }
    });
    (port, seen)
}

fn local(port: u16, trusted: &[u8]) {
    TEST.with(|t| *t.borrow_mut() = Some((port, roots(trusted))));
}

const LOCAL: &[&str] = &["127.0.0.1", "localhost"];

fn options() -> Options<'static> {
    Options {
        limit: 1000,
        ..Options::hosts(LOCAL)
    }
}

#[test]
fn only_plain_https_on_port_443() {
    for good in [
        "https://example.com/x",
        "HTTPS://Example.com:443/a?b=1",
        "https://[::1]/",
        "https://example.com/a file?q=a b", // a space is encoded, not refused
    ] {
        assert!(check_url(good, None).is_ok(), "{good}");
    }
    for (bad, message) in [
        (
            "http://example.com/",
            "only plain https:// addresses are allowed",
        ),
        (
            "https://u:p@example.com/",
            "only plain https:// addresses are allowed",
        ),
        (
            "https://example.com:8443/",
            "only plain https:// addresses are allowed",
        ),
        (
            "https://example.com/#x",
            "only plain https:// addresses are allowed",
        ),
        (
            "https://example.com/#",
            "only plain https:// addresses are allowed",
        ),
        ("https:///x", "only plain https:// addresses are allowed"),
        ("https://example.com/\n", "not a valid address"),
        (
            "ftp://example.com/",
            "only plain https:// addresses are allowed",
        ),
    ] {
        assert_eq!(check_url(bad, None).unwrap_err().message, message, "{bad}");
    }
    let long = format!("https://example.com/{}", "a".repeat(8192));
    assert_eq!(
        check_url(&long, None).unwrap_err().message,
        "not a valid address"
    );
}

#[test]
fn hosts_limit_the_first_url() {
    assert!(check_url("https://API.github.com/x", Some(&["api.github.com"])).is_ok());
    let e = check_url("https://evil.com/x", Some(&["api.github.com"])).unwrap_err();
    assert_eq!(
        (e.kind, e.message.as_str()),
        ("NetError", "evil.com is not an allowed host")
    );
}

#[test]
fn bounds_and_hosts_are_required_up_front() {
    let e = block_on(get(
        "https://localhost/",
        None,
        &Options {
            limit: 0,
            ..options()
        },
    ))
    .unwrap_err();
    assert_eq!(
        (e.kind, e.message.as_str()),
        ("ValueError", "limit must be 1..268435456")
    );
    let options = Options {
        deadline: Duration::from_secs(1801),
        ..options()
    };
    let e = block_on(get("https://localhost/", None, &options)).unwrap_err();
    assert_eq!(e.message, "deadline must be in (0, 1800] seconds");
}

#[test]
fn a_cancelled_request_never_connects() {
    let cancel = Cancel::new();
    cancel.cancel();
    let options = Options {
        cancel: Some(cancel),
        ..options()
    };
    let e = block_on(get("https://localhost/file", None, &options)).unwrap_err();
    assert_eq!(e.message, "cancelled");
}

#[test]
fn urls_are_normalized_like_in_decky() {
    let url = |text: &str| {
        let url = Url::parse(text).unwrap();
        format!("https://{}{}", url.host_header(), url.target)
    };
    assert_eq!(url("https://Example.com"), "https://example.com/");
    assert_eq!(
        url("https://a.b/a b/ż?q=a b&c=ż"),
        "https://a.b/a%20b/%C5%BC?q=a+b&c=%C5%BC"
    );
    assert_eq!(url("https://a.b/a/./b/../c/.."), "https://a.b/a/");
    let from = Url::parse("https://a.b/x/y?q=1").unwrap();
    assert_eq!(from.join("../z").unwrap(), "https://a.b/z");
    assert_eq!(from.join("//c.d/z").unwrap(), "https://c.d/z");
    // only a leading scheme makes it absolute (urljoin)
    assert_eq!(
        from.join("/dl?next=https://x").unwrap(),
        "https://a.b/dl?next=https://x"
    );
    assert_eq!(from.join("z?u=a://b").unwrap(), "https://a.b/x/z?u=a://b");
    assert_eq!(from.join("HTTPS://c.d/z").unwrap(), "HTTPS://c.d/z");
    assert_eq!(from.join("http://c.d/z").unwrap(), "http://c.d/z");
    assert_eq!(from.join("ftp:z").unwrap(), "ftp:z");
    assert_eq!(from.join("https:z").unwrap(), "https://a.b/x/z");
    assert_eq!(from.join("1a:z").unwrap(), "https://a.b/x/1a:z");
    // what is encoded stays so unless it did not need it; a lone % is encoded
    assert_eq!(
        url("https://a.b/%41%2f%7e%zz%4?q=%20%2B%41"),
        "https://a.b/A%2F~%25zz%254?q=%20%2BA"
    );
}

fn address() -> impl Strategy<Value = String> {
    let host = prop_oneof![
        "[A-Za-z0-9._-]{1,24}",
        Just(String::from("[::1]")),
        Just(String::new()),
    ];
    (
        prop_oneof![Just("https"), Just("HTTPS"), Just("http")],
        host,
        prop::option::of(any::<u16>()),
        "[A-Za-z0-9/._~%?#&=@:+\\[\\]-]{0,48}",
    )
        .prop_map(|(scheme, host, port, rest)| {
            format!(
                "{scheme}://{host}{}{rest}",
                port.map_or_else(String::new, |port| format!(":{port}"))
            )
        })
}

/// The page that redirects.
fn page() -> impl Strategy<Value = Url> {
    let host = prop::sample::select(vec!["a.b", "A.b:443", "a.b:8443", "[::1]"]);
    (host, "(/[a./%?é]{0,10})?")
        .prop_map(|(host, path)| Url::parse(&format!("https://{host}{path}")).unwrap())
}

/// The rest of a `Location`; no slash first, which would make `/` and `https:` name a host.
fn rest() -> impl Strategy<Value = String> {
    "([a-z0-9 .%?#&=@:é\\[\\]\\\\\u{1}][a-z0-9 .%?#&=@:é/\\[\\]\\\\\u{1}]{0,16})?"
}

proptest! {
    #[test]
    fn generated_addresses_parse_without_panicking(text in prop_oneof![address(), any::<String>()]) {
        if let Some(url) = Url::parse(&text) {
            prop_assert!(!url.host.is_empty());
            prop_assert!(url.target.starts_with('/'));
            let again = format!("https://{}{}", url.host_header(), url.target);
            prop_assert_eq!(Url::parse(&again), Some(url));
        }
    }

    #[test]
    fn a_location_without_a_host_stays_on_the_server(from in page(), start in prop::sample::select(vec![
        "/", "?", "#", "./", "../../", "a/", "a?u=", "https:", "HTTPS:/", "1a:", "é:",
    ]), rest in rest()) {
        let location = format!("{start}{rest}");
        let joined = from.join(&location).unwrap();
        let next = Url::parse(&joined).expect("an address");
        prop_assert_eq!((&next.host, next.port), (&from.host, from.port));
        prop_assert_eq!(check_url(&joined, Some(&[&from.host])).is_ok(), from.port == 443, "{}", joined);
        let path = |url: &Url| url.target.split('?').next().unwrap().to_owned();
        match start {
            "#" => prop_assert_eq!(next, from),
            "?" => prop_assert_eq!(path(&next), path(&from)),
            _ => {}
        }
    }

    #[test]
    fn a_location_with_a_host_or_another_scheme_is_kept_as_it_is(from in page(), start in prop::sample::select(vec![
        "//", "https://", "HTTPS://", "http://", "http:", "ftp:", "a+b-c.1:",
    ]), rest in rest()) {
        let location = format!("{start}{rest}");
        let scheme = if start == "//" { "https:" } else { "" };
        prop_assert_eq!(from.join(&location), Some(format!("{scheme}{location}")));
    }

    #[test]
    fn any_location_stays_on_the_server_or_names_where_it_goes(from in page(), location in any::<String>()) {
        let joined = from.join(&location).unwrap();
        let stays = Url::parse(&joined).is_some_and(|next| (&next.host, next.port) == (&from.host, from.port));
        prop_assert!(stays || joined == location || joined == format!("https:{location}"), "{}", joined);
    }
}

#[test]
fn the_limits_of_an_address_and_a_request() {
    let long = |n: usize| format!("https://a.b/{}", "a".repeat(n - "https://a.b/".len()));
    assert!(check_url(&long(8192), None).is_ok());
    assert_eq!(
        check_url(&long(8193), None).unwrap_err().message,
        "not a valid address"
    );
    assert!(check_url("https://a.b/\u{7f}", None).is_err());
    let ok = |options: Options| check_bounds(&options).is_ok();
    assert!(ok(Options {
        limit: MAX_BODY,
        deadline: MAX_DEADLINE,
        range: Some((0, 999)),
        ..options()
    }));
    assert!(ok(Options {
        limit: 1,
        range: Some((4, 4)), // one byte
        ..options()
    }));
    assert!(!ok(Options {
        limit: MAX_BODY + 1,
        ..options()
    }));
    assert!(!ok(Options {
        range: Some((0, 1000)),
        ..options()
    }));
    assert!(!ok(Options {
        range: Some((5, 4)),
        ..options()
    }));
}

/// Everything that needs the server, in one runtime (a local server per test would be slower, not clearer).
#[test]
fn requests_against_a_local_server() {
    if !cpu_supported() {
        return; // graviola cannot run here: the refusal is tested below
    }
    block_on(async {
        let (port, seen) = server().await;
        local(port, CA);
        let url = |path: &str| format!("https://127.0.0.1:{port}{path}");
        let options = options();

        // a good body, with a User-Agent
        assert_eq!(get(&url("/file"), None, &options).await.unwrap(), b"hello");
        assert_eq!(
            get(&url("/agent"), None, &options).await.unwrap(),
            USER_AGENT.as_bytes()
        );

        // the pinned hash
        let sha = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert_eq!(
            get(&url("/file"), Some(&sha.to_uppercase()), &options)
                .await
                .unwrap(),
            b"hello"
        );
        let e = get(&url("/file"), Some(&"0".repeat(64)), &options)
            .await
            .unwrap_err();
        assert_eq!(
            (e.kind, e.message.as_str()),
            ("Mismatch", "not the expected file (SHA-256 differs)")
        );

        // only 200, with its status
        let e = get(&url("/missing"), None, &options).await.unwrap_err();
        assert_eq!((e.message.as_str(), e.status), ("HTTP 404", Some(404)));
        let response = request("GET", &url("/missing"), b"", &options)
            .await
            .unwrap();
        assert_eq!(response.status, 404, "a plain request answers any status");

        // limits by header and by body, cut bodies
        let e = get(&url("/large-header"), None, &options)
            .await
            .unwrap_err();
        assert_eq!(
            (e.kind, e.message.as_str()),
            ("TooLarge", "larger than expected")
        );
        assert_eq!(
            get(&url("/large-body"), None, &options)
                .await
                .unwrap_err()
                .kind,
            "TooLarge"
        );
        let e = get(&url("/short"), None, &options).await.unwrap_err();
        assert_eq!(e.message, "the connection dropped before the end");

        // the deadline covers the whole request; cancel ends it
        let quick = Options {
            deadline: Duration::from_millis(300),
            ..options.clone()
        };
        assert_eq!(
            get(&url("/slow"), None, &quick).await.unwrap_err().message,
            "the server took too long"
        );
        let cancel = Cancel::new();
        let stop = cancel.clone();
        tokio::task::spawn_local(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            stop.cancel();
        });
        let cancelling = Options {
            cancel: Some(cancel),
            ..options.clone()
        };
        assert_eq!(
            get(&url("/slow"), None, &cancelling)
                .await
                .unwrap_err()
                .message,
            "cancelled"
        );

        // a live cancel does not stop a request
        let live = Options {
            cancel: Some(Cancel::new()),
            ..options.clone()
        };
        assert_eq!(get(&url("/file"), None, &live).await.unwrap(), b"hello");
        assert_eq!(
            request("GET", &url("/file"), b"", &options)
                .await
                .unwrap()
                .header("content-length"),
            Some("5")
        );

        // a POST redirected with 301, 302 or 303 is sent again as a GET without its body; 307 keeps both
        for (status, method, then) in [
            (301, "POST", "GET"),
            (302, "POST", "GET"),
            (303, "POST", "GET"),
            (307, "POST", "POST"),
            (301, "PUT", "PUT"),
            (303, "PUT", "GET"),
        ] {
            let answer = request(method, &url(&format!("/to-echo-{status}")), b"x", &options)
                .await
                .unwrap();
            let head = String::from_utf8_lossy(&answer.body).into_owned();
            assert!(
                head.starts_with(&format!("{then} /echo-headers ")),
                "{status} {method}: {head}"
            );
        }

        // every redirect is checked the same way
        assert_eq!(
            get(&url("/to-file"), None, &options).await.unwrap(),
            b"hello"
        );
        let never = Options {
            redirects: Redirects::Never,
            ..options.clone()
        };
        let e = get(&url("/to-file"), None, &never).await.unwrap_err();
        assert_eq!(
            e.message,
            "the server redirected the request, which is not allowed here"
        );
        let e = get(&url("/to-other"), None, &options).await.unwrap_err();
        assert_eq!(e.message, "example.com is not an allowed host");
        let narrow = Options {
            redirects: Redirects::To(vec!["localhost".into()]),
            ..options.clone()
        };
        let e = get(&url("/to-file"), None, &narrow).await.unwrap_err();
        assert_eq!(e.message, "127.0.0.1 is not an allowed host");
        let e = get(&url("/loop"), None, &options).await.unwrap_err();
        assert_eq!(
            (e.message.as_str(), e.status),
            ("HTTP 302", Some(302)),
            "at most 10 redirects"
        );
        assert_eq!(
            seen.borrow().iter().filter(|(p, _)| p == "/loop").count(),
            11
        );

        // TLS is always verified
        local(port, OTHER_CA);
        let e = get(&url("/file"), None, &options).await.unwrap_err();
        assert!(e.tls && is_certificate_error(&e), "{e:?}");
        assert!(
            e.message.starts_with("could not connect ("),
            "{}",
            e.message
        );
        local(port, CA);
        let e = get(&format!("https://localhost:{port}/file"), None, &options).await;
        assert_eq!(e.unwrap(), b"hello", "the name in the certificate");
    });
}

#[test]
fn a_refused_connection_is_a_network_error() {
    if !cpu_supported() {
        return;
    }
    block_on(async {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        local(port, CA);
        let e = get(&format!("https://127.0.0.1:{port}/"), None, &options())
            .await
            .unwrap_err();
        assert!(
            e.message.starts_with("could not connect ("),
            "{}",
            e.message
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            e.message,
            "could not connect ([Errno 111] Connection refused)"
        );
        assert!(!e.tls && !is_certificate_error(&e));
        assert_eq!(e.to_string(), e.message);
    });
}

/// The texts DeckyLS 1.x showed (Python on SteamOS's glibc), whatever libc the backend was built with.
#[test]
fn connection_failures_read_as_in_python() {
    let gai =
        |text: &str| std::io::Error::other(format!("failed to lookup address information: {text}"));
    assert_eq!(
        reason(&gai("Name does not resolve")),
        "[Errno -2] Name or service not known"
    );
    assert_eq!(
        reason(&gai("Name or service not known")),
        "[Errno -2] Name or service not known"
    );
    assert_eq!(
        reason(&gai("Try again")),
        "[Errno -3] Temporary failure in name resolution"
    );
    for (musl, shown) in [
        ("Invalid flags", "[Errno -1] Bad value for ai_flags"),
        (
            "Non-recoverable error",
            "[Errno -4] Non-recoverable failure in name resolution",
        ),
        (
            "No address associated with hostname",
            "[Errno -5] No address associated with hostname",
        ),
        (
            "Unrecognized address family or invalid length",
            "[Errno -6] ai_family not supported",
        ),
        (
            "Unrecognized socket type",
            "[Errno -7] ai_socktype not supported",
        ),
        (
            "Unrecognized service",
            "[Errno -8] Servname not supported for ai_socktype",
        ),
        ("Out of memory", "[Errno -10] Memory allocation failure"),
        ("System error", "[Errno -11] System error"),
        ("Overflow", "[Errno -12] Argument buffer overflow"),
    ] {
        assert_eq!(reason(&gai(musl)), shown);
    }
    assert_eq!(
        reason(&gai("something new")),
        "failed to lookup address information: something new"
    );
    #[cfg(unix)]
    {
        let refused = std::io::Error::from_raw_os_error(111);
        assert_eq!(reason(&refused), "[Errno 111] Connection refused");
        let timeout = std::io::Error::from_raw_os_error(110);
        assert_eq!(reason(&timeout), "[Errno 110] Connection timed out");
    }
    assert_eq!(
        network(&"timed out").message,
        "could not connect (timed out)"
    ); // Python's socket.timeout
    assert_eq!(
        reason(&std::io::Error::other("tls: bad certificate")),
        "tls: bad certificate"
    );
}

#[test]
fn an_unknown_host_reads_as_pythons_gaierror() {
    if !cpu_supported() {
        return;
    }
    block_on(async {
        let hosts: &[&str] = &["deckykit-test.invalid"];
        let e = get(
            "https://deckykit-test.invalid/",
            None,
            &Options::hosts(hosts),
        )
        .await
        .unwrap_err();
        // -2 with a DNS server, -3 without a network
        #[cfg(target_os = "linux")]
        assert!(
            e.message == "could not connect ([Errno -2] Name or service not known)"
                || e.message
                    == "could not connect ([Errno -3] Temporary failure in name resolution)",
            "{}",
            e.message
        );
        assert!(
            e.message.starts_with("could not connect ("),
            "{}",
            e.message
        );
    });
}

/// The files in `folder` this process has open.
#[cfg(target_os = "linux")]
fn open_in(folder: &std::path::Path) -> usize {
    std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(|fd| std::fs::read_link(fd.unwrap().path()).ok())
        .filter(|file| file.starts_with(folder))
        .count()
}

/// On Windows an anonymous file is in its folder until it is closed.
#[cfg(windows)]
fn open_in(folder: &std::path::Path) -> usize {
    std::fs::read_dir(folder).unwrap().count()
}

#[test]
fn a_failed_spool_has_closed_its_file_when_it_answers() {
    if !cpu_supported() {
        return;
    }
    block_on(async {
        let (port, _) = server().await;
        local(port, CA);
        let url = format!("https://127.0.0.1:{port}/range-short");
        let part = Options {
            range: Some((1, 3)),
            ..options()
        };
        let dir = crate::TempDir::new();
        // the writer is another thread: without the wait it is late in some of these
        for _ in 0..100 {
            spool(&url, &dir.0, None, &part, None).await.unwrap_err();
            assert_eq!(open_in(&dir.0), 0);
        }
    });
}

#[tokio::test]
async fn a_writer_that_hangs_holds_nobody_up() {
    let hanging = ended(tokio::spawn(std::future::pending::<()>()));
    let answered = tokio::time::timeout(Duration::from_secs(10), hanging).await;
    assert!(answered.is_ok());
}

#[test]
fn a_part_of_a_file_and_a_spooled_body() {
    if !cpu_supported() {
        return;
    }
    block_on(async {
        let (port, _) = server().await;
        local(port, CA);
        let url = |path: &str| format!("https://127.0.0.1:{port}{path}");
        let part = Options {
            range: Some((1, 3)),
            limit: 3,
            ..options()
        };
        assert_eq!(get(&url("/range"), None, &part).await.unwrap(), b"ell");
        let wrong = "the server did not send the requested part of the file";
        for (path, why) in [
            ("/file", wrong),
            ("/range-other", wrong),
            ("/range-short", "the connection dropped before the end"),
        ] {
            let e = get(&url(path), None, &part).await.unwrap_err();
            assert_eq!((e.kind, e.message.as_str()), ("NetError", why), "{path}");
        }
        let e = get(&url("/missing"), None, &part).await.unwrap_err();
        assert_eq!(e.status, Some(404));
        for range in [(3, 1), (0, 3)] {
            let bad = Options {
                range: Some(range),
                ..part.clone()
            };
            let e = get(&url("/range"), None, &bad).await.unwrap_err();
            assert_eq!(e.kind, "ValueError", "{range:?}");
        }

        // spooled: read from its start, no file left in its folder, progress heard
        let dir = crate::TempDir::new();
        let heard = std::cell::RefCell::new(vec![]);
        let progress = |n| heard.borrow_mut().push(n);
        let hello = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        let mut first = spool(
            &url("/file"),
            &dir.0,
            Some(hello),
            &options(),
            Some(&progress),
        )
        .await
        .unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(&mut first, &mut text).unwrap();
        assert_eq!(text, "hello");
        assert_eq!(heard.borrow().last(), Some(&5));
        let mut file = spool(&url("/range"), &dir.0, None, &part, None)
            .await
            .unwrap();
        text.clear();
        std::io::Read::read_to_string(&mut file, &mut text).unwrap();
        assert_eq!(text, "ell");
        #[cfg(unix)]
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
        let e = spool(
            &url("/file"),
            &dir.0,
            Some(&"0".repeat(64)),
            &options(),
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(e.kind, "Mismatch");
        drop((first, file, e));
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
        // no such folder: the system's temp folder
        let file = spool(&url("/file"), &dir.join("gone"), None, &options(), None).await;
        assert!(file.is_ok());
        let cancel = Cancel::new();
        cancel.cancel();
        let stopped = Options {
            cancel: Some(cancel),
            ..options()
        };
        let e = spool(&url("/file"), &dir.0, None, &stopped, None)
            .await
            .unwrap_err();
        assert_eq!(e.message, "cancelled");

        // saved to a path: replaced whole, with its mode; a mismatch keeps the old file and leaves nothing beside it
        let dest = dir.join("saved.bin");
        download(&url("/file"), &dest, Some(hello), &options(), Some(0o600))
            .await
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello");
        #[cfg(unix)]
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(
                &std::fs::metadata(&dest).unwrap().permissions()
            ) & 0o777,
            0o600
        );
        let e = download(&url("/range"), &dest, Some(hello), &part, None)
            .await
            .unwrap_err();
        assert_eq!(e.kind, "Mismatch");
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello");
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);
        let e = download(&url("/file"), &dir.join("gone/x"), None, &stopped, None)
            .await
            .unwrap_err();
        assert_eq!(e.message, "cancelled");
    });
}

#[test]
fn a_large_download_leaves_the_runtime_free() {
    if !cpu_supported() {
        return;
    }
    block_on(async {
        let (port, _) = server().await;
        local(port, CA);
        let ticks = std::rc::Rc::new(std::cell::Cell::new(0u32));
        let counter = ticks.clone();
        let ticker = tokio::task::spawn_local(async move {
            loop {
                counter.set(counter.get() + 1);
                tokio::task::yield_now().await;
            }
        });
        let dir = crate::TempDir::new();
        let dest = dir.join("big.bin");
        let big = Options {
            limit: BIG,
            ..options()
        };
        let url = format!("https://127.0.0.1:{port}/big");
        let sha = crate::fs::hex(&<sha2::Sha256 as sha2::Digest>::digest(vec![b'x'; BIG]));
        download(&url, &dest, Some(&sha), &big, None).await.unwrap();
        ticker.abort();
        assert_eq!(std::fs::metadata(&dest).unwrap().len(), BIG as u64);
        assert_eq!(crate::fs::sha256_file(&dest).unwrap(), sha);
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);
        assert!(ticks.get() > 10, "{}", ticks.get());
        // a path that cannot be written: a disk error, after the body arrived whole
        let e = download(&url, &dir.join("big.bin/x"), None, &big, None)
            .await
            .unwrap_err();
        assert!(e.message.starts_with(NOT_SAVED), "{}", e.message);
        // plugins compare the kind and show the text
        assert_eq!(
            (e.kind, NOT_SAVED),
            ("NetError", "the file could not be saved")
        );
    });
}

#[test]
fn ssl_cert_file_replaces_the_roots_as_in_python() {
    assert_eq!(roots_from(Some(CA)).len(), 1);
    assert_eq!(roots_from(Some(&[CA, OTHER_CA].concat())).len(), 2);
    let webpki = webpki_roots::TLS_SERVER_ROOTS.len();
    assert_eq!(roots_from(None).len(), webpki);
    assert_eq!(roots_from(Some(b"not a certificate")).len(), webpki);
}

#[test]
fn a_server_the_ssl_cert_file_trusts_is_trusted() {
    if !cpu_supported() {
        return;
    }
    let dir = crate::TempDir::new();
    let file = dir.join("ca.pem");
    std::fs::write(&file, CA).unwrap();
    let name = "net::tests::a_server_the_ssl_cert_file_trusts_is_trusted";
    if !crate::again_with(name, &[("SSL_CERT_FILE", file.as_os_str())]) {
        return;
    }
    let config = tls_config(); // the real one: no test server is set yet
    block_on(async {
        let (port, _) = server().await;
        TEST.with(|t| *t.borrow_mut() = Some((port, config)));
        let url = format!("https://127.0.0.1:{port}/file");
        assert_eq!(get(&url, None, &options()).await.unwrap(), b"hello");
    });
}

/// The runtime's end waits for the threads it started. Without a network a lookup takes 5 s, and a stopped plugin stayed
/// that long.
#[test]
fn a_lookup_does_not_hold_up_the_end_of_the_runtime() {
    let threads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let started = threads.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .on_thread_start(move || {
            started.fetch_add(1, Ordering::SeqCst);
        })
        .build()
        .unwrap();
    let found = runtime.block_on(lookup("localhost", 443)).unwrap();
    assert!(
        found
            .iter()
            .all(|a| a.ip().is_loopback() && a.port() == 443)
    );
    assert_eq!(threads.load(Ordering::SeqCst), 0);
}

/// With a `getent` of its own in PATH: a `.local` name nobody on the network has to answer for.
#[cfg(unix)]
#[test]
fn a_local_name_is_asked_of_the_system() {
    let dir = crate::TempDir::new();
    let name = "net::tests::a_local_name_is_asked_of_the_system";
    if !crate::again_with(name, &[("PATH", dir.0.as_os_str())]) {
        return;
    }
    let getent = Path::new(&std::env::var_os("PATH").unwrap()).join("getent");
    let script = "#!/bin/sh
[ \"$*\" = 'ahosts -- printer.local' ] || exit 2
echo '127.0.0.1 STREAM printer.local'
echo '127.0.0.1 DGRAM'
echo '::1 STREAM'
";
    std::fs::write(&getent, script).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o700);
    std::fs::set_permissions(&getent, mode).unwrap();
    block_on(async {
        let found = lookup("printer.local", 443).await.unwrap();
        let each_once = ["127.0.0.1:443", "[::1]:443"].map(|a| a.parse().unwrap());
        assert_eq!(found, each_once);
        assert!(lookup("other.local", 443).await.is_err());
    });
}

/// `/dev/mqueue` is such a file system every user can write to; exFAT on an SD card is another.
#[cfg(target_os = "linux")]
#[test]
fn a_file_system_without_unnamed_files_still_gets_a_spool() {
    let folder = Path::new("/dev/mqueue");
    if !folder.is_dir() {
        return;
    }
    let file = anonymous(folder).unwrap();
    let ours = std::fs::read_link(format!(
        "/proc/self/fd/{}",
        std::os::fd::AsRawFd::as_raw_fd(&file)
    ))
    .unwrap();
    let ours = ours.to_string_lossy().into_owned();
    assert!(ours.contains(".dk-spool-"), "{ours}");
    assert!(ours.ends_with(" (deleted)"), "{ours}");
}

/// Without it the program would be stopped, or every request refused, on the wrong processor.
#[cfg(target_os = "linux")]
#[test]
fn the_processor_check_agrees_with_the_kernel() {
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap();
    let (line, needed): (_, &[&str]) = if cfg!(target_arch = "aarch64") {
        ("Features", &["aes", "sha2", "pmull", "asimd"])
    } else {
        let needed = &[
            "aes",
            "ssse3",
            "avx",
            "avx2",
            "adx",
            "bmi1",
            "bmi2",
            "pclmulqdq",
        ];
        ("flags", needed)
    };
    let flags = info.lines().find(|l| l.starts_with(line)).unwrap();
    let has = |flag: &&str| flags.split_whitespace().any(|f| f == *flag);
    assert_eq!(cpu_supported(), needed.iter().all(has));
}

#[test]
fn cross_host_redirect_strips_auth_and_cookie_headers() {
    if !cpu_supported() {
        return;
    }
    block_on(async {
        let (port, _) = server().await;
        local(port, CA);
        let opts = Options {
            headers: vec![
                ("Authorization".into(), "Bearer secret-token".into()),
                ("Cookie".into(), "session=topsecret".into()),
                ("X-Keep".into(), "still-here".into()),
            ],
            ..options()
        };
        let same = String::from_utf8(
            get(
                &format!("https://127.0.0.1:{port}/to-same-headers"),
                None,
                &opts,
            )
            .await
            .unwrap(),
        )
        .unwrap();
        assert!(
            same.contains("secret-token"),
            "same-host keeps auth: {same}"
        );
        assert!(
            same.contains("session=topsecret"),
            "same-host keeps cookie: {same}"
        );
        assert!(
            same.contains("still-here"),
            "same-host keeps custom header: {same}"
        );

        let cross = String::from_utf8(
            get(
                &format!("https://127.0.0.1:{port}/to-localhost-headers"),
                None,
                &opts,
            )
            .await
            .unwrap(),
        )
        .unwrap();
        assert!(
            !cross.contains("secret-token"),
            "cross-host strips auth: {cross}"
        );
        assert!(
            !cross.contains("session=topsecret"),
            "cross-host strips cookie: {cross}"
        );
        assert!(
            cross.contains("still-here"),
            "cross-host keeps custom header: {cross}"
        );

        let bounce = String::from_utf8(
            get(
                &format!("https://127.0.0.1:{port}/bounce-start"),
                None,
                &opts,
            )
            .await
            .unwrap(),
        )
        .unwrap();
        assert!(
            !bounce.contains("secret-token"),
            "bounce back to initial host keeps auth stripped: {bounce}"
        );
        assert!(
            !bounce.contains("session=topsecret"),
            "bounce back to initial host keeps cookie stripped: {bounce}"
        );
        assert!(
            bounce.contains("still-here"),
            "bounce back keeps custom header: {bounce}"
        );
    });
}
