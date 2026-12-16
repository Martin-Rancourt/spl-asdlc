//! Optional wake hints. No event field is passed to a tick.
//!
//! The relay pushes hints over a WebSocket its queue accepts with the
//! Durable Objects Hibernation API: a held connection costs the relay no
//! duration, where an HTTP long poll billed it for as long as it waited.
use crate::config::{Bridge, SecretRef};
use std::time::Duration;

pub fn valid_url(url: &str) -> bool {
    regex::Regex::new(r"^https://[A-Za-z0-9](?:[A-Za-z0-9.-]*[A-Za-z0-9])?(?::[0-9]{1,5})?$")
        .expect("constant regex")
        .is_match(url)
}

/// Periodic deadlines never move because of webhook traffic.
pub struct Schedule {
    interval: Duration,
    next: Duration,
}
impl Schedule {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            next: Duration::ZERO,
        }
    }
    pub fn due(&mut self, now: Duration, wake: bool) -> bool {
        if now >= self.next {
            self.next = now + self.interval;
            true
        } else {
            wake
        }
    }
    pub fn remaining(&self, now: Duration) -> Duration {
        self.next.saturating_sub(now)
    }
}

fn credentials(
    bridge: &Bridge,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<(String, String), String> {
    let url = bridge
        .queue_url
        .as_deref()
        .filter(|u| valid_url(u))
        .ok_or("invalid queue URL")?;
    let Some(SecretRef::Env(name)) = &bridge.queue_token else {
        return Err("missing queue_token reference".into());
    };
    let token = env(name)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("set {name}"))?;
    Ok((url.to_owned(), token))
}

fn request(
    bridge: &Bridge,
    path: &str,
    timeout: Duration,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String, String> {
    let (url, token) = credentials(bridge, env)?;
    // Never follow redirects with the queue credential; never report response bodies or URLs.
    let config = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(timeout.max(Duration::from_millis(1))))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let mut response = agent
        .get(format!("{url}{path}"))
        .header("Authorization", format!("Bearer {token}"))
        .config()
        .http_status_as_error(false)
        .build()
        .call()
        .map_err(|_| "queue request failed (check connectivity and credentials)")?;
    if response.status() != 200 {
        return Err(status_error(response.status().as_u16()));
    }
    response
        .body_mut()
        .with_config()
        .limit(65536)
        .read_to_string()
        .map_err(|_| "invalid queue response".into())
}

/// What a refused queue request means, never its body nor its URL.
fn status_error(status: u16) -> String {
    match status {
        401 | 403 => "queue refused the credentials or the repository".into(),
        // The relay's object cannot run: a plan quota (Durable Objects
        // duration) or an outage. Polling covers it until it recovers.
        503 => "relay unavailable (plan quota or outage)".into(),
        // A relay older than this bridge, or one this bridge is too old for.
        426 => "relay and bridge disagree on the queue protocol; redeploy the relay".into(),
        s => format!("unexpected queue status {s}"),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    repository: String,
    kind: String,
}
fn wake(body: &str, repository: &str) -> Result<bool, String> {
    let events: Vec<Event> = serde_json::from_str(body).map_err(|_| "invalid queue events")?;
    if events.len() > 128 {
        return Err("too many queue events".into());
    }
    Ok(events.iter().any(|e| {
        e.repository.eq_ignore_ascii_case(repository) && !e.kind.is_empty() && e.kind.len() <= 64
    }))
}

/// Waits up to `wait` for a hint on one WebSocket connection and closes it.
/// A destructive delivery is sufficient: a lost hint is recovered by
/// periodic polling. A relay that ends the connection early is an error, so
/// a caller never reconnects in a tight loop.
pub fn pull(
    bridge: &Bridge,
    repository: &str,
    wait: Duration,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<bool, String> {
    use tungstenite::{Error, HandshakeError, client::IntoClientRequest};
    if crate::github::RepoSlug::parse(repository).is_none()
        || repository
            .bytes()
            .any(|b| !b.is_ascii_alphanumeric() && !b"/._-".contains(&b))
    {
        return Err("invalid repository".into());
    }
    let (url, token) = credentials(bridge, env)?;
    let host = url.trim_start_matches("https://");
    let address = if host.contains(':') {
        host.to_owned()
    } else {
        format!("{host}:443")
    };
    let deadline = std::time::Instant::now() + wait;
    let failed = || "queue connection failed (check connectivity and credentials)".to_string();
    let mut request = format!("wss://{host}/events?repository={repository}")
        .into_client_request()
        .map_err(|_| "invalid queue URL")?;
    request.headers_mut().insert(
        "Authorization",
        format!("Bearer {token}")
            .parse()
            .map_err(|_| "invalid queue token")?,
    );
    let connect = Duration::from_secs(5);
    let stream = std::net::ToSocketAddrs::to_socket_addrs(&address)
        .map_err(|_| failed())?
        .find_map(|a| std::net::TcpStream::connect_timeout(&a, connect).ok())
        .ok_or_else(failed)?;
    stream
        .set_read_timeout(Some(connect))
        .map_err(|_| failed())?;
    stream
        .set_write_timeout(Some(connect))
        .map_err(|_| failed())?;
    // Redirects are never followed: tungstenite only reports them.
    let (mut socket, _) = match tungstenite::client_tls(request, stream) {
        Ok(pair) => pair,
        Err(HandshakeError::Failure(Error::Http(response))) => {
            return Err(status_error(response.status().as_u16()));
        }
        Err(_) => return Err(failed()),
    };
    let result = listen(&mut socket, deadline, repository, |s, left| match s {
        tungstenite::stream::MaybeTlsStream::Rustls(s) => s.get_ref().set_read_timeout(Some(left)),
        tungstenite::stream::MaybeTlsStream::Plain(s) => s.set_read_timeout(Some(left)),
        _ => Err(std::io::ErrorKind::Unsupported.into()),
    });
    // Best effort: the relay drops a socket that vanishes without a close.
    let _ = socket.close(None);
    let _ = socket.flush();
    result
}

/// Reads hints until one wakes `repository` or `deadline` passes.
fn listen<S: std::io::Read + std::io::Write>(
    socket: &mut tungstenite::WebSocket<S>,
    deadline: std::time::Instant,
    repository: &str,
    timeout: impl Fn(&S, Duration) -> std::io::Result<()>,
) -> Result<bool, String> {
    use tungstenite::{Error, Message};
    let failed = || "queue connection failed (check connectivity and credentials)".to_string();
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Ok(false);
        }
        timeout(socket.get_ref(), left).map_err(|_| failed())?;
        match socket.read() {
            Ok(Message::Text(text)) => {
                if wake(text.as_str(), repository)? {
                    return Ok(true);
                }
            }
            // Pings are answered by tungstenite; nothing else is expected.
            Ok(Message::Close(_)) | Err(Error::ConnectionClosed | Error::AlreadyClosed) => {
                return Err("relay closed the queue connection".into());
            }
            Ok(_) => {}
            Err(Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(false);
            }
            Err(_) => return Err(failed()),
        }
    }
}

/// Read-only health check; does not consume pending hints.
pub fn health(
    bridge: &Bridge,
    repository: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    if repository
        .bytes()
        .any(|b| !b.is_ascii_alphanumeric() && !b"/._-".contains(&b))
    {
        return Err("invalid repository".into());
    }
    request(
        bridge,
        &format!("/health?repository={repository}"),
        Duration::from_secs(5),
        env,
    )
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_queue_credentials_fail_before_connecting_and_do_not_stop_the_schedule() {
        let mut bridge = crate::config::spec_example::config().bridge;
        bridge.queue_url = Some("https://relay.example.org".into());
        bridge.queue_token = Some(SecretRef::Env("QUEUE_TOKEN".into()));
        assert_eq!(
            pull(&bridge, "example-org/acme", Duration::ZERO, &|_| None).unwrap_err(),
            "set QUEUE_TOKEN"
        );
        let mut schedule = Schedule::new(Duration::from_secs(60));
        assert!(schedule.due(Duration::ZERO, false));
        assert!(!schedule.due(Duration::from_secs(59), false));
        assert!(schedule.due(Duration::from_secs(60), false));
        assert!(schedule.due(Duration::from_secs(180), false));
    }

    #[test]
    fn hints_never_change_periodic_deadlines() {
        let mut s = Schedule::new(Duration::from_secs(60));
        assert!(s.due(Duration::ZERO, false));
        for t in 1..60 {
            assert!(s.due(Duration::from_secs(t), true));
        }
        assert_eq!(s.remaining(Duration::from_secs(59)), Duration::from_secs(1));
        assert!(s.due(Duration::from_secs(60), false));
        assert!(!s.due(Duration::from_secs(61), false));
    }
    #[test]
    fn only_matching_minimal_hints_wake_a_tick() {
        assert!(wake(r#"[{"repository":"ORG/repo","kind":"push"}]"#, "org/repo").unwrap());
        assert!(!wake(r#"[{"repository":"else/repo","kind":"push"}]"#, "org/repo").unwrap());
        assert!(!wake("[]", "org/repo").unwrap());
        assert!(
            wake(
                r#"[{"repository":"org/repo","kind":"push","merge":true}]"#,
                "org/repo"
            )
            .is_err()
        );
        assert!(wake("not json", "org/repo").is_err());
    }
    /// A local relay that sends `messages`, then closes or keeps silent.
    fn relay(messages: Vec<&'static str>, close: bool) -> std::net::TcpStream {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut socket = tungstenite::accept(server.accept().unwrap().0).unwrap();
            for m in messages {
                socket.send(tungstenite::Message::text(m)).unwrap();
            }
            if close {
                let _ = socket.close(None);
                let _ = socket.flush();
            }
            std::thread::sleep(Duration::from_secs(2));
        });
        std::net::TcpStream::connect(address).unwrap()
    }

    fn listen_to(stream: std::net::TcpStream, wait: Duration) -> Result<bool, String> {
        let (mut socket, _) = tungstenite::client("ws://relay.example.org/events", stream).unwrap();
        listen(
            &mut socket,
            std::time::Instant::now() + wait,
            "org/repo",
            |s, left| s.set_read_timeout(Some(left)),
        )
    }

    #[test]
    fn a_pushed_hint_wakes_and_silence_waits_out_the_period() {
        // The wake is checked against a deadline far beyond its path, not a
        // 300 ms bound a loaded machine misses (ASDLC-JFY3); the silence
        // keeps its short wait, checked by a lower bound only.
        let wait = Duration::from_millis(300);
        let long = Duration::from_secs(30);
        let other = r#"[{"repository":"else/repo","kind":"push"}]"#;
        let mine = r#"[{"repository":"org/repo","kind":"push"}]"#;
        let started = std::time::Instant::now();
        assert_eq!(listen_to(relay(vec![other, mine], false), long), Ok(true));
        assert!(started.elapsed() < long, "a hint wakes before the deadline");
        let started = std::time::Instant::now();
        assert_eq!(listen_to(relay(vec![other], false), wait), Ok(false));
        assert!(started.elapsed() >= wait, "silence holds the connection");
    }

    #[test]
    fn a_relay_that_hangs_up_is_an_error_so_nobody_reconnects_in_a_loop() {
        assert_eq!(
            listen_to(relay(vec![], true), Duration::from_secs(1)),
            Err("relay closed the queue connection".into())
        );
    }

    #[test]
    fn a_relay_over_its_quota_is_named_without_its_body() {
        assert_eq!(
            status_error(503),
            "relay unavailable (plan quota or outage)"
        );
        assert!(status_error(426).contains("redeploy the relay"));
        assert_eq!(status_error(418), "unexpected queue status 418");
    }

    #[test]
    fn credentials_cannot_be_sent_to_an_embedded_user_or_path() {
        for u in [
            "http://example.org",
            "https://user@localhost",
            "https://example.org/path",
            "https://example.org?q=x",
            "https://example.org#x",
        ] {
            assert!(!valid_url(u));
        }
        assert!(valid_url("https://relay.example.org"));
    }
}
