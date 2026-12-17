//! **Asking a service, kindly**: HTTPS with rustls and the roots built in (the same on Android),
//! a User-Agent that names only the app, a budget of requests a day for each service that stays
//! well under what it allows, a pause between two requests, and waiting when a service says so
//! or cannot be reached. Nothing is sent while online lookups are off.
//!
//! Every request is counted, by service and day, in the library's file (`requests`), and logged
//! (`meta` in the log), so that what the app asked can be read.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::store::Store;

/// A service, and how it is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Service {
    /// Its name, in the counts and the log.
    pub name: &'static str,
    /// The most requests in a day (UTC).
    pub per_day: u32,
    /// The least time between two requests.
    pub gap: Duration,
}

/// regvault: its public API answers 1,000 requests a day for each address on its metadata, and
/// 100 a minute. Requests are strictly user-triggered, paced safely under 100/min, and counted
/// transparently against the 1,000/day ceiling.
pub const REGVAULT: Service =
    Service { name: "regvault", per_day: 1000, gap: Duration::from_millis(650) };

/// IGDB (via Twitch OAuth2): allows 4 requests per second per user application.
pub const IGDB: Service =
    Service { name: "igdb", per_day: 100_000, gap: Duration::from_millis(260) };

/// SteamGridDB API v2: personal Bearer key for optional Heroes, transparent Logos, and Grids.
pub const STEAMGRIDDB: Service =
    Service { name: "steamgriddb", per_day: 25_000, gap: Duration::from_millis(250) };

/// Hasheous: it asks that its limits are kept. One request a second, and 200 a day.
pub const HASHEOUS: Service =
    Service { name: "hasheous", per_day: 200, gap: Duration::from_secs(1) };

/// Arcade Database: it asks for one connection at a time and names no limit; one request a second.
pub const ARCADE: Service =
    Service { name: "arcadedb", per_day: 5000, gap: Duration::from_secs(1) };

/// The hub and the pictures of our own runs, on emuforge.org.
pub const HUB: Service = Service { name: "hub", per_day: 1000, gap: Duration::from_millis(100) };

const MINUTE: Duration = Duration::from_secs(60);

impl Service {
    /// The first wait after a connection that it dropped. Arcade Database drops one now and then,
    /// and takes the next.
    fn dropped(self) -> Duration {
        if self == ARCADE { Duration::from_secs(3) } else { MINUTE }
    }
}

/// The longest wait for a service that could not be reached: the network can come back.
const UNREACHABLE: Duration = Duration::from_secs(15 * 60);

/// What a service answered.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// What was asked for, and its ETag.
    Body(Vec<u8>, Option<String>),
    /// It is not there.
    Missing,
    /// It did not change since the ETag that was sent.
    Same,
    /// Credentials or token were rejected (HTTP 401 / 403).
    Unauthorized(u16),
}

/// Why a request was not made, or did not get an answer: it is made again later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Later {
    /// Online lookups are off.
    Off,
    /// The service said to wait, or could not be reached, or today's budget is spent.
    Waiting,
}

/// When a service may be asked again.
#[derive(Default)]
struct Wait {
    last: Option<Instant>,
    until: Option<Instant>,
    /// How many times in a row it said to wait or could not be reached.
    strikes: u32,
}

/// The User-Agent: the app and its version, and nothing of the player.
pub fn user_agent() -> String {
    format!("emuforge-frontend/{}", env!("CARGO_PKG_VERSION"))
}

/// The network.
pub struct Net {
    agent: ureq::Agent,
    online: Arc<AtomicBool>,
    waits: HashMap<&'static str, Wait>,
}

/// Current Unix timestamp in seconds.
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Today, in days since 1970 (UTC).
pub fn today() -> i64 {
    now_secs() / 86_400
}

impl Net {
    /// The network, while `online` says that lookups are on.
    pub fn new(online: Arc<AtomicBool>) -> Self {
        let config = ureq::Agent::config_builder()
            .user_agent(user_agent())
            .http_status_as_error(false)
            .https_only(true)
            .max_redirects(3)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(30)))
            .build();
        Self { agent: config.into(), online, waits: HashMap::new() }
    }

    /// Whether a service can be asked now: lookups are on, it did not say to wait, and today's
    /// budget is not spent.
    pub fn can_ask(&self, service: Service, store: &Store) -> bool {
        self.online.load(Ordering::Relaxed)
            && self
                .waits
                .get(service.name)
                .and_then(|w| w.until)
                .is_none_or(|until| Instant::now() >= until)
            && store.requests(service.name, today()) < service.per_day
    }

    /// **Asks a service for `url`**, with the ETag of what was had before, and takes at most
    /// `limit` bytes of its answer.
    ///
    /// # Errors
    /// [`Later`]: nothing was asked, or no answer came; ask again later.
    pub fn get(
        &mut self,
        service: Service,
        store: &Store,
        url: &str,
        etag: Option<&str>,
        limit: u64,
    ) -> Result<Answer, Later> {
        if !self.online.load(Ordering::Relaxed) {
            return Err(Later::Off);
        }
        if !self.can_ask(service, store) {
            return Err(Later::Waiting);
        }
        let wait = self.waits.entry(service.name).or_default();
        if let Some(last) = wait.last {
            let next = last + service.gap;
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            }
        }
        wait.last = Some(Instant::now());
        store.count(service.name, today());
        let mut request = self.agent.get(url);
        if let Some(etag) = etag {
            request = request.header("If-None-Match", etag);
        }
        let path = redact_url(url);
        let response = match request.call() {
            Ok(response) => response,
            Err(e) => {
                log::info!(target: "meta", "{}: {path}: {e}", service.name);
                self.strike(service, None, service.dropped(), UNREACHABLE);
                return Err(Later::Waiting);
            }
        };
        let status = response.status().as_u16();
        log::info!(target: "meta", "{}: {path}: {status}", service.name);
        self.finish_response(service, &path, response, limit)
    }

    /// **Sends a URL-encoded form `POST`** (e.g. Twitch OAuth2 token exchange). Never logs form
    /// bodies or secrets.
    ///
    /// # Errors
    /// [`Later`]: offline, throttled, or network failure.
    pub fn post_form(
        &mut self,
        service: Service,
        store: &Store,
        url: &str,
        form_body: &str,
        limit: u64,
    ) -> Result<Answer, Later> {
        self.pace(service, store)?;
        let path = redact_url(url);
        let response = match self
            .agent
            .post(url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .send(form_body)
        {
            Ok(response) => response,
            Err(e) => {
                log::info!(target: "meta", "{}: {path}: {e}", service.name);
                self.strike(service, None, service.dropped(), UNREACHABLE);
                return Err(Later::Waiting);
            }
        };
        let status = response.status().as_u16();
        log::info!(target: "meta", "{}: POST {path}: {status}", service.name);
        self.finish_response(service, &path, response, limit)
    }

    /// **Sends an IGDB Apicalypse `POST` query** with `Client-ID` and `Authorization: Bearer`
    /// headers. Never logs credentials or bearer tokens.
    ///
    /// # Errors
    /// [`Later`]: offline, throttled, or network failure.
    pub fn post_igdb(
        &mut self,
        store: &Store,
        url: &str,
        client_id: &str,
        bearer: &str,
        query: &str,
        limit: u64,
    ) -> Result<Answer, Later> {
        self.pace(IGDB, store)?;
        let path = redact_url(url);
        let response = match self
            .agent
            .post(url)
            .header("Client-ID", client_id)
            .header("Authorization", &format!("Bearer {bearer}"))
            .header("Accept", "application/json")
            .header("Content-Type", "text/plain")
            .send(query)
        {
            Ok(response) => response,
            Err(e) => {
                log::info!(target: "meta", "igdb: {path}: {e}");
                self.strike(IGDB, None, MINUTE, UNREACHABLE);
                return Err(Later::Waiting);
            }
        };
        let status = response.status().as_u16();
        log::info!(target: "meta", "igdb: POST {path}: {status}");
        self.finish_response(IGDB, &path, response, limit)
    }

    /// **Sends a Bearer-authenticated JSON `GET`** (e.g. SteamGridDB API v2). Never logs keys.
    ///
    /// # Errors
    /// [`Later`]: offline, throttled, or network failure.
    pub fn get_bearer(
        &mut self,
        service: Service,
        store: &Store,
        url: &str,
        bearer: &str,
        limit: u64,
    ) -> Result<Answer, Later> {
        self.pace(service, store)?;
        let path = redact_url(url);
        let response = match self
            .agent
            .get(url)
            .header("Authorization", &format!("Bearer {bearer}"))
            .header("Accept", "application/json")
            .call()
        {
            Ok(response) => response,
            Err(e) => {
                log::info!(target: "meta", "{}: {path}: {e}", service.name);
                self.strike(service, None, service.dropped(), UNREACHABLE);
                return Err(Later::Waiting);
            }
        };
        let status = response.status().as_u16();
        log::info!(target: "meta", "{}: GET {path}: {status}", service.name);
        self.finish_response(service, &path, response, limit)
    }

    fn pace(&mut self, service: Service, store: &Store) -> Result<(), Later> {
        if !self.online.load(Ordering::Relaxed) {
            return Err(Later::Off);
        }
        if !self.can_ask(service, store) {
            return Err(Later::Waiting);
        }
        let wait = self.waits.entry(service.name).or_default();
        if let Some(last) = wait.last {
            let next = last + service.gap;
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            }
        }
        wait.last = Some(Instant::now());
        store.count(service.name, today());
        Ok(())
    }

    fn finish_response(
        &mut self,
        service: Service,
        path: &str,
        mut response: ureq::http::Response<ureq::Body>,
        limit: u64,
    ) -> Result<Answer, Later> {
        let status = response.status().as_u16();
        match status {
            200 => {
                let etag =
                    response.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_owned);
                match response.body_mut().with_config().limit(limit).read_to_vec() {
                    Ok(body) => {
                        self.waits.entry(service.name).or_default().strikes = 0;
                        Ok(Answer::Body(body, etag))
                    }
                    Err(e) => {
                        log::info!(target: "meta", "{}: {path}: {e}", service.name);
                        self.strike(service, None, service.dropped(), UNREACHABLE);
                        Err(Later::Waiting)
                    }
                }
            }
            304 => Ok(Answer::Same),
            401 | 403 => Ok(Answer::Unauthorized(status)),
            // Not there, or not a key that it knows: the answer is kept.
            400 | 404 | 410 | 422 => Ok(Answer::Missing),
            _ => {
                // 429, 5xx and anything else: wait as long as it says, or longer each time.
                let after = response
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<u64>().ok());
                self.strike(
                    service,
                    after.map(Duration::from_secs),
                    MINUTE,
                    Duration::from_secs(86_400),
                );
                Err(Later::Waiting)
            }
        }
    }

    /// How long a service is not asked yet, where it is to be waited for.
    pub fn wait_of(&self, service: Service) -> Option<Duration> {
        let until = self.waits.get(service.name)?.until?;
        until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())
    }

    /// Waits before asking a service again: as long as it said, or `first`, which doubles each
    /// time in a row, up to `most`.
    fn strike(
        &mut self,
        service: Service,
        said: Option<Duration>,
        first: Duration,
        most: Duration,
    ) {
        let wait = self.waits.entry(service.name).or_default();
        wait.strikes += 1;
        let doubled = first * 2u32.saturating_pow(wait.strikes.min(11) - 1);
        let wait_for = said.unwrap_or(doubled).min(most);
        wait.until = Some(Instant::now() + wait_for);
        log::info!(target: "meta", "{}: asked again in {} s", service.name, wait_for.as_secs());
    }
}

/// Strips the scheme and redacts any secret-bearing query parameter values before logging a URL.
pub fn redact_url(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let Some((base, query)) = rest.split_once('?') else { return rest.to_owned() };
    let clean: Vec<String> = query
        .split('&')
        .map(|part| match part.split_once('=') {
            Some((k, _))
                if matches!(
                    k.to_ascii_lowercase().as_str(),
                    "client_secret"
                        | "secret"
                        | "password"
                        | "sspassword"
                        | "devpassword"
                        | "token"
                ) =>
            {
                format!("{k}=***")
            }
            _ => part.to_owned(),
        })
        .collect();
    format!("{base}?{}", clean.join("&"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_sent_while_lookups_are_off() {
        let store = Store::in_memory().expect("a store");
        let mut net = Net::new(Arc::new(AtomicBool::new(false)));
        // An address that would fail if it were asked.
        let asked = net.get(HUB, &store, "https://invalid.invalid/", None, 10);
        assert_eq!(asked, Err(Later::Off));
        assert_eq!(store.requests("hub", today()), 0);
    }

    #[test]
    fn a_spent_budget_asks_nothing() {
        let store = Store::in_memory().expect("a store");
        let tiny = Service { name: "tiny", per_day: 2, gap: Duration::ZERO };
        store.count("tiny", today());
        store.count("tiny", today());
        let mut net = Net::new(Arc::new(AtomicBool::new(true)));
        assert!(!net.can_ask(tiny, &store));
        assert_eq!(
            net.get(tiny, &store, "https://invalid.invalid/", None, 10),
            Err(Later::Waiting)
        );
        assert_eq!(store.requests("tiny", today()), 2);
    }

    #[test]
    fn a_dropped_connection_is_a_short_wait_for_the_arcade_only() {
        let mut net = Net::new(Arc::new(AtomicBool::new(true)));
        let wait = |net: &mut Net, service: Service| {
            net.strike(service, None, service.dropped(), UNREACHABLE);
            net.wait_of(service).expect("it waits").as_secs_f32().round() as u32
        };
        assert_eq!([0; 5].map(|_| wait(&mut net, ARCADE)), [3, 6, 12, 24, 48]);
        assert_eq!(wait(&mut net, REGVAULT), 60);
        assert_eq!(net.wait_of(IGDB), None);
    }

    #[test]
    fn the_user_agent_names_only_the_app() {
        assert!(user_agent().starts_with("emuforge-frontend/"));
        assert!(!user_agent().contains(' '));
    }
}
