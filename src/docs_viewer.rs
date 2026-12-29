//! **Remote markdown documentation viewer** for `Settings -> Docs`.
//!
//! Fetches each emuforge repository's `docs/SUMMARY.md` and linked markdown pages (how it was
//! made, architecture, hardware docs, etc.) remotely from GitHub on a background thread rather
//! than baking emulator docs into the frontend binary.
//!
//! - **Zero-poll idle & zero draw-time disk I/O:** all disk cache reads/writes and HTTPS requests
//!   run on a dedicated worker thread (`docs-worker`) that wakes the UI through `Waker`.
//! - **Graceful offline & error handling:** serves fresh or stale cached files from
//!   `<data_dir>/docs_cache/<repo>/<path>` when offline, and presents clear loading, offline,
//!   and retryable error states otherwise.
//! - **Unified input:** supports mouse wheel, touch swipe, keyboard, and gamepad scrolling.

use std::collections::HashMap;
#[cfg(not(target_family = "wasm"))]
use std::path::PathBuf;
use std::path::{Component, Path};
#[cfg(not(target_family = "wasm"))]
use std::sync::mpsc::{Receiver, Sender, channel};
#[cfg(not(target_family = "wasm"))]
use std::sync::{Arc, Mutex, PoisonError};
#[cfg(not(target_family = "wasm"))]
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(not(target_family = "wasm"))]
use forge_app::standalone::Waker;

use crate::cores::CATALOG;
use crate::draw::{Canvas, Face, Image, Rect, Text};
use crate::icons::ui;
use crate::setup::Setup;
use crate::setup_view::Hit;
use crate::theme::Theme;

/// Maximum remote markdown payload size accepted from GitHub (1 MiB).
#[cfg(not(target_family = "wasm"))]
const MAX_DOC_BYTES: u64 = 1 << 20;

/// Freshness window for cached remote markdown files when online (24 hours).
#[cfg(not(target_family = "wasm"))]
const CACHE_TTL_SECS: u64 = 24 * 60 * 60;

/// One documentable emuforge repository shown in `Settings -> Docs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocRepo {
    /// GitHub repository slug under `emuforge/` (e.g. `"at00emu"`, `"nx2emu"`, `"frontend"`).
    pub repo: &'static str,
    /// Human-readable console or project name.
    pub title: &'static str,
    /// Short label for badges and breadcrumbs.
    pub label: &'static str,
    /// Optional catalog folder id for matching bundled icons.
    pub folder: Option<&'static str>,
}

/// Returns all emuforge documentation repositories (frontend, emuserver, and all official emulator cores).
#[must_use]
pub fn doc_repos() -> Vec<DocRepo> {
    let mut list = Vec::with_capacity(CATALOG.len() + 2);
    list.push(DocRepo {
        repo: "frontend",
        title: crate::i18n::t("settings.about.frontend_title"),
        label: "Frontend",
        folder: None,
    });
    list.push(DocRepo {
        repo: "emuserver",
        title: "emuserver",
        label: crate::i18n::t("common.server"),
        folder: None,
    });
    for entry in CATALOG {
        list.push(DocRepo {
            repo: entry.emulator_id,
            title: entry.name,
            label: entry.label,
            folder: Some(entry.folder),
        });
    }
    list
}

/// Raw GitHub URL for a documentation markdown file under `emuforge/<repo>/main/docs/<path>`.
#[must_use]
pub fn raw_doc_url(repo: &str, rel_path: &str) -> String {
    format!("https://raw.githubusercontent.com/emuforge/{repo}/main/docs/{rel_path}")
}

/// Public GitHub web URL for opening a doc page in the user's browser.
#[must_use]
pub fn web_doc_url(repo: &str, rel_path: &str) -> String {
    format!("https://github.com/emuforge/{repo}/blob/main/docs/{rel_path}")
}

/// Public emuforge.org docs URL fallback.
#[must_use]
pub fn site_docs_url(repo: &str) -> String {
    if matches!(repo, "frontend" | "emuserver") {
        format!("https://github.com/emuforge/{repo}/tree/main/docs")
    } else {
        format!("https://emuforge.org/emulators/{repo}/docs/")
    }
}

/// Validates and normalizes a relative markdown path inside `docs/` (rejects `..`, absolute paths,
/// URLs, and non-markdown files).
#[must_use]
pub fn sanitize_doc_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim().split('#').next().unwrap_or("").trim();
    if trimmed.is_empty()
        || trimmed.contains("://")
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
    {
        return None;
    }
    let mut parts = Vec::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_str()?;
                if s.is_empty() || s.contains('\\') {
                    return None;
                }
                parts.push(s);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    let joined = parts.join("/");
    if !joined.to_ascii_lowercase().ends_with(".md") {
        return None;
    }
    Some(joined)
}

/// One entry in a repository's parsed `docs/SUMMARY.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TocItem {
    /// Section heading (e.g. `"Design"`, `"Hardware and formats"`).
    Section(String),
    /// Clickable markdown page link.
    Page {
        /// Display title from `[Title](path.md)`.
        title: String,
        /// Sanitized relative path inside `docs/` (e.g. `"how-it-was-made.md"`, `"hw/tia.md"`).
        path: String,
        /// Nesting level (`0` = top-level, `1+` = nested sub-document).
        indent: u8,
    },
}

/// Parses mdBook-style `docs/SUMMARY.md` into navigable sections and page entries.
#[must_use]
pub fn parse_summary(src: &str) -> Vec<TocItem> {
    let mut out = Vec::new();
    for raw_line in src.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix('#') {
            let text = heading.trim_start_matches('#').trim();
            if !text.is_empty() && !text.eq_ignore_ascii_case("summary") {
                out.push(TocItem::Section(text.to_owned()));
            }
            continue;
        }
        let leading_spaces = raw_line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
        let indent = u8::try_from((leading_spaces / 2).min(3)).unwrap_or(0);
        let stripped = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .unwrap_or(trimmed)
            .trim();
        if let Some((title, target)) = parse_md_link(stripped)
            && let Some(clean_path) = sanitize_doc_path(target)
        {
            out.push(TocItem::Page { title: strip_inline(title), path: clean_path, indent });
        }
    }
    out
}

/// Extracts `(label, url)` from a `[label](url)` markdown link at the start of `s`.
fn parse_md_link(s: &str) -> Option<(&str, &str)> {
    let rest = s.strip_prefix('[')?;
    let close_bracket = rest.find("](")?;
    let label = rest[..close_bracket].trim();
    let after = &rest[close_bracket + 2..];
    let close_paren = after.find(')')?;
    let target = after[..close_paren].trim();
    if label.is_empty() || target.is_empty() {
        return None;
    }
    Some((label, target))
}

/// Strips inline markdown syntax (`**bold**`, `*italic*`, `` `code` ``, `[label](url)`,
/// `![alt](url)`) into clean readable prose.
#[must_use]
pub fn strip_inline(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Image: ![alt](url)
        if bytes[i] == b'!'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'['
            && let Some((alt, end)) = extract_bracket_link(raw, i + 1)
        {
            if !alt.is_empty() {
                out.push('[');
                out.push_str(alt);
                out.push(']');
            }
            i = end;
            continue;
        }
        // Link: [label](url)
        if bytes[i] == b'['
            && let Some((label, end)) = extract_bracket_link(raw, i)
        {
            out.push_str(&strip_inline(label));
            i = end;
            continue;
        }
        // Inline emphasis or code markers
        if bytes[i] == b'`' || bytes[i] == b'*' {
            i += 1;
            continue;
        }
        if bytes[i] == b'_'
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && (i + 1 >= bytes.len()
                || bytes[i + 1] == b'_'
                || !bytes[i + 1].is_ascii_alphanumeric())
        {
            i += 1;
            continue;
        }
        let ch = raw[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_bracket_link(s: &str, start: usize) -> Option<(&str, usize)> {
    let rest = s.get(start + 1..)?;
    let mid = rest.find("](")?;
    let label = &rest[..mid];
    let after_mid = &rest[mid + 2..];
    let end_rel = after_mid.find(')')?;
    let next_idx = start + 1 + mid + 2 + end_rel + 1;
    Some((label, next_idx))
}

/// Structured block parsed from a remote markdown document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MdBlock {
    /// Heading (`level` 1..=4).
    Heading {
        /// Heading depth (`1`..=`4`).
        level: u8,
        /// Plain heading text.
        text: String,
    },
    /// Body paragraph.
    Paragraph(String),
    /// Bulleted or numbered list item.
    ListItem {
        /// Nesting level (`0`..=`3`).
        indent: u8,
        /// Bullet or number marker (`"-"`, `"1."`, etc.).
        marker: String,
        /// Item text.
        text: String,
    },
    /// Blockquote or GitHub alert (`NOTE`, `TIP`, `IMPORTANT`, `WARNING`, `CAUTION`).
    Callout {
        /// Optional alert label (empty for plain blockquotes).
        label: String,
        /// Quote body text.
        text: String,
    },
    /// Fenced code block lines.
    Code(Vec<String>),
    /// Markdown pipe table.
    Table {
        /// Header cells.
        headers: Vec<String>,
        /// Data rows.
        rows: Vec<Vec<String>>,
    },
    /// Horizontal divider rule.
    Rule,
}

/// Parses a GitHub-flavored markdown document into renderable [`MdBlock`] elements.
#[must_use]
pub fn parse_markdown(src: &str) -> Vec<MdBlock> {
    let lines: Vec<&str> = src.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let raw = lines[i];
        let trimmed = raw.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Fenced code block (``` or ~~~)
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let fence = if trimmed.starts_with("```") { "```" } else { "~~~" };
            let mut code_lines = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with(fence) {
                code_lines.push(lines[i].to_owned());
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            blocks.push(MdBlock::Code(code_lines));
            continue;
        }

        // Horizontal rule
        if is_rule(trimmed) {
            blocks.push(MdBlock::Rule);
            i += 1;
            continue;
        }

        // ATX Heading (# .. ####)
        if trimmed.starts_with('#') {
            let level = trimmed.bytes().take_while(|&b| b == b'#').count().min(4) as u8;
            let text = strip_inline(trimmed[level as usize..].trim().trim_end_matches('#').trim());
            if !text.is_empty() {
                blocks.push(MdBlock::Heading { level, text });
            }
            i += 1;
            continue;
        }

        // Blockquote / GitHub Alert
        if trimmed.starts_with('>') {
            let mut label = String::new();
            let mut parts = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim();
                let Some(rest) = t.strip_prefix('>') else { break };
                let content = rest.trim();
                if label.is_empty()
                    && parts.is_empty()
                    && content.starts_with("[!")
                    && let Some(end) = content.find(']')
                {
                    label = content[2..end].trim().to_ascii_uppercase();
                    let tail = content[end + 1..].trim();
                    if !tail.is_empty() {
                        parts.push(strip_inline(tail));
                    }
                    i += 1;
                    continue;
                }
                if !content.is_empty() {
                    parts.push(strip_inline(content));
                }
                i += 1;
            }
            let text = parts.join(" ");
            if !text.is_empty() || !label.is_empty() {
                blocks.push(MdBlock::Callout { label, text });
            }
            continue;
        }

        // Pipe table (header row followed by |---|---| divider row)
        if trimmed.contains('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1].trim()) {
            let headers = split_table_row(trimmed);
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() {
                let row_line = lines[i].trim();
                if row_line.is_empty() || !row_line.contains('|') {
                    break;
                }
                rows.push(split_table_row(row_line));
                i += 1;
            }
            if !headers.is_empty() {
                blocks.push(MdBlock::Table { headers, rows });
            }
            continue;
        }

        // Unordered or ordered list item
        if let Some((indent, marker, text)) = parse_list_line(raw) {
            let mut full = strip_inline(text);
            i += 1;
            while i < lines.len() {
                let next = lines[i];
                let nt = next.trim();
                if nt.is_empty()
                    || nt.starts_with('#')
                    || nt.starts_with('>')
                    || nt.starts_with("```")
                    || is_rule(nt)
                    || parse_list_line(next).is_some()
                {
                    break;
                }
                if next.starts_with("  ") || next.starts_with('\t') {
                    if !full.is_empty() {
                        full.push(' ');
                    }
                    full.push_str(&strip_inline(nt));
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(MdBlock::ListItem { indent, marker, text: full });
            continue;
        }

        // Plain paragraph (join consecutive non-special lines)
        let mut para = Vec::new();
        while i < lines.len() {
            let line = lines[i];
            let t = line.trim();
            if t.is_empty()
                || t.starts_with('#')
                || t.starts_with('>')
                || t.starts_with("```")
                || t.starts_with("~~~")
                || is_rule(t)
                || parse_list_line(line).is_some()
                || (t.contains('|')
                    && i + 1 < lines.len()
                    && is_table_separator(lines[i + 1].trim()))
            {
                break;
            }
            // Skip raw HTML tags like `<p align="center">` or `<img ...>` used in README headers.
            if t.starts_with('<') && t.ends_with('>') {
                i += 1;
                continue;
            }
            para.push(strip_inline(t));
            i += 1;
        }
        let text = para.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            blocks.push(MdBlock::Paragraph(text));
        }
    }

    blocks
}

fn is_rule(trimmed: &str) -> bool {
    let clean: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    clean.len() >= 3
        && (clean.bytes().all(|b| b == b'-')
            || clean.bytes().all(|b| b == b'*')
            || clean.bytes().all(|b| b == b'_'))
}

fn is_table_separator(trimmed: &str) -> bool {
    if !trimmed.contains('-') || !trimmed.contains('|') {
        return false;
    }
    trimmed.trim_matches('|').split('|').all(|cell| {
        let c = cell.trim();
        !c.is_empty() && c.bytes().all(|b| matches!(b, b'-' | b':' | b' '))
    })
}

fn split_table_row(line: &str) -> Vec<String> {
    line.trim().trim_matches('|').split('|').map(|cell| strip_inline(cell.trim())).collect()
}

fn parse_list_line(raw: &str) -> Option<(u8, String, &str)> {
    let spaces = raw.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
    let indent = u8::try_from((spaces / 2).min(3)).unwrap_or(0);
    let trimmed = raw.trim_start();
    if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
        return Some((indent, "•".to_owned(), rest.trim()));
    }
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && digits <= 3 {
        let after = &trimmed[digits..];
        if let Some(rest) = after.strip_prefix(". ") {
            return Some((indent, format!("{}.", &trimmed[..digits]), rest.trim()));
        }
    }
    None
}

/// Source provenance of a loaded markdown document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocSource {
    /// Freshly fetched over HTTPS from GitHub.
    Remote,
    /// Served by the connected `emuserver` instance.
    Server,
    /// Served from fresh local disk cache while online (or `emuserver` cache hit).
    Cached,
    /// Served from local or server disk cache while offline.
    CachedOffline,
}

impl DocSource {
    /// Short badge text shown in the reader header.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Remote => "GitHub",
            Self::Server => "Server",
            Self::Cached => "Cached",
            Self::CachedOffline => "Cached (Offline)",
        }
    }

    /// Maps `emuserver`'s `X-Docs-Cache` response header (`"hit"`, `"stale"`, `"miss"`) to a
    /// [`DocSource`].
    #[must_use]
    pub fn from_server_cache_header(header: &str) -> Self {
        match header.trim().to_ascii_lowercase().as_str() {
            "hit" => Self::Cached,
            "stale" => Self::CachedOffline,
            _ => Self::Server,
        }
    }
}

/// Loading state for either a repository's TOC or a single markdown page.
#[derive(Clone, Debug)]
pub enum LoadState<T> {
    /// Fetch request in flight on background worker.
    Loading,
    /// Loaded content plus source provenance.
    Ready(T, DocSource),
    /// Offline and no cached copy exists on disk.
    Offline,
    /// Network or HTTP failure with human-readable error message.
    Error(String),
}

/// Drill-down page inside `Settings -> Docs`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DocsPage {
    /// Top-level list of emuforge repositories (Frontend + all official emulators).
    #[default]
    Systems,
    /// Parsed `docs/SUMMARY.md` table of contents for one repository.
    Topics {
        /// Index into [`doc_repos`].
        repo_idx: usize,
    },
    /// Scrollable markdown reader for a single document.
    Reader {
        /// Index into [`doc_repos`].
        repo_idx: usize,
        /// Sanitized relative path inside `docs/` (e.g. `"how-it-was-made.md"`).
        path: String,
        /// Display title of the document.
        title: String,
    },
}

/// Hit targets emitted by the Docs viewer inside `Settings`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocsHit {
    /// Open a repository's table of contents (index into `doc_repos()`).
    OpenRepo(usize),
    /// Open a page from the active repository's TOC (index among `TocItem::Page` entries).
    OpenPage(usize),
    /// Return up one level (`Reader -> Topics -> Systems`).
    Back,
    /// Force-refresh the current TOC or document from GitHub.
    Refresh,
    /// Open the current repo or document on GitHub in the user's browser.
    OpenWeb,
}

/// Scroll command queued by gamepad/keyboard input and consumed by `SetupView`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocsScroll {
    /// Relative scroll delta in logical pixels (positive = scroll down).
    Delta(i32),
    /// Page scroll step in percent of viewport height (e.g. `75` = 75% down, `-75` = 75% up).
    PagePercent(i32),
    /// Reset scroll to top of page.
    Top,
}

/// Full UI state for `Settings -> Docs` owned by [`Setup`].
#[derive(Clone, Debug, Default)]
pub struct DocsState {
    /// Current drill-down page (`Systems`, `Topics`, or `Reader`).
    pub page: DocsPage,
    /// Highlighted row in `Systems` or `Topics` (page index among clickable items).
    pub selected: usize,
    /// Focused header action in `Reader` (`None` = content scroll focus, `Some(0..=2)` = Back/Refresh/GitHub).
    pub reader_btn: Option<usize>,
    /// Loaded TOCs keyed by repo slug (`"at00emu"`, `"frontend"`, ...).
    pub tocs: HashMap<String, LoadState<Vec<TocItem>>>,
    /// Loaded parsed markdown blocks keyed by `"{repo}/{path}"`.
    pub docs: HashMap<String, LoadState<Vec<MdBlock>>>,
    /// Pending scroll command consumed during `SetupView::draw_docs`.
    pub pending_scroll: Option<DocsScroll>,
    /// Last known reader viewport height (for page-scroll steps).
    pub last_viewport_h: f32,
}

impl DocsState {
    /// Clickable page entries (`(title, path)`) in the currently open repository's TOC.
    #[must_use]
    pub fn current_pages(&self) -> Vec<(String, String)> {
        let DocsPage::Topics { repo_idx } = self.page else { return Vec::new() };
        let repos = doc_repos();
        let Some(repo) = repos.get(repo_idx) else { return Vec::new() };
        let Some(LoadState::Ready(items, _)) = self.tocs.get(repo.repo) else {
            return Vec::new();
        };
        items
            .iter()
            .filter_map(|item| match item {
                TocItem::Page { title, path, .. } => Some((title.clone(), path.clone())),
                TocItem::Section(_) => None,
            })
            .collect()
    }

    /// Document cache key (`"{repo}/{path}"`).
    #[must_use]
    pub fn doc_key(repo: &str, path: &str) -> String {
        format!("{repo}/{path}")
    }

    /// URL for the current page's "Open on GitHub" action.
    #[must_use]
    pub fn current_web_url(&self) -> String {
        let repos = doc_repos();
        match &self.page {
            DocsPage::Systems => "https://github.com/emuforge".to_owned(),
            DocsPage::Topics { repo_idx } => repos.get(*repo_idx).map_or_else(
                || "https://github.com/emuforge".to_owned(),
                |r| site_docs_url(r.repo),
            ),
            DocsPage::Reader { repo_idx, path, .. } => repos.get(*repo_idx).map_or_else(
                || "https://github.com/emuforge".to_owned(),
                |r| web_doc_url(r.repo, path),
            ),
        }
    }

    /// Whether any TOC or document fetch is currently in flight.
    #[must_use]
    pub fn is_loading(&self) -> bool {
        self.tocs.values().any(|s| matches!(s, LoadState::Loading))
            || self.docs.values().any(|s| matches!(s, LoadState::Loading))
    }

    /// Injects a loaded TOC (useful for deterministic tests and background worker delivery).
    pub fn set_toc(&mut self, repo: &str, state: LoadState<Vec<TocItem>>) {
        self.tocs.insert(repo.to_owned(), state);
    }

    /// Injects a loaded document (useful for deterministic tests and background worker delivery).
    pub fn set_doc(&mut self, repo: &str, path: &str, state: LoadState<Vec<MdBlock>>) {
        self.docs.insert(Self::doc_key(repo, path), state);
    }

    /// Applies a completed [`DocsReply`] to the TOC or document cache.
    pub fn apply_reply(&mut self, reply: DocsReply) {
        match reply {
            DocsReply::Summary { repo, state } => self.set_toc(&repo, state),
            DocsReply::Document { repo, path, state } => self.set_doc(&repo, &path, state),
        }
    }
}

/// Connected `emuserver` endpoint used to fetch docs instead of reaching out to GitHub directly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocsServer {
    /// Server base URL (may include `#sha256=...` accepted self-signed certificate suffix).
    pub url: String,
    /// Pairing or root key (`efk_...` / `efr_...`) sent as Bearer auth.
    pub key: String,
}

/// Request sent to the background docs fetcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocsRequest {
    /// Repository slug under `emuforge/` (e.g. `"at00emu"`).
    pub repo: String,
    /// Relative doc path inside `docs/` (`"SUMMARY.md"` for TOC).
    pub path: String,
    /// Whether `path` is `SUMMARY.md` (parsed into TOC) vs a markdown page.
    pub is_summary: bool,
    /// Whether online network requests are currently allowed (`settings.online`).
    pub online: bool,
    /// Skip fresh cache and re-fetch from GitHub (or `emuserver` with `?refresh=1`) when online.
    pub force_refresh: bool,
    /// Connected `emuserver` target; when `Some`, native fetches go through `emuserver` instead of
    /// contacting GitHub directly.
    pub server: Option<DocsServer>,
}

/// Completed fetch result returned from the background docs worker.
#[derive(Clone, Debug)]
pub enum DocsReply {
    /// Completed `SUMMARY.md` fetch.
    Summary {
        /// Repository slug.
        repo: String,
        /// Outcome.
        state: LoadState<Vec<TocItem>>,
    },
    /// Completed markdown document fetch.
    Document {
        /// Repository slug.
        repo: String,
        /// Sanitized relative path inside `docs/`.
        path: String,
        /// Outcome.
        state: LoadState<Vec<MdBlock>>,
    },
}

/// Background worker handle for non-blocking remote markdown fetching & disk caching.
#[cfg(not(target_family = "wasm"))]
pub struct DocsWorker {
    tx: Sender<DocsRequest>,
    rx: Receiver<DocsReply>,
    in_flight: usize,
    waker: Arc<Mutex<Waker>>,
}

#[cfg(not(target_family = "wasm"))]
impl DocsWorker {
    /// Spawns the background docs worker thread backed by `<data_dir>/docs_cache/`.
    #[must_use]
    pub fn new(data_dir: PathBuf) -> Self {
        let (tx, req_rx) = channel::<DocsRequest>();
        let (rep_tx, rx) = channel::<DocsReply>();
        let waker = Arc::new(Mutex::new(Waker::none()));
        let waker_bg = Arc::clone(&waker);
        let cache_root = data_dir.join("docs_cache");
        let _ = std::thread::Builder::new().name("docs-worker".into()).spawn(move || {
            let config = ureq::Agent::config_builder()
                .user_agent(crate::meta::net::user_agent())
                .http_status_as_error(false)
                .https_only(true)
                .max_redirects(3)
                .timeout_connect(Some(Duration::from_secs(8)))
                .timeout_global(Some(Duration::from_secs(20)))
                .build();
            let agent: ureq::Agent = config.into();
            while let Ok(req) = req_rx.recv() {
                let reply = handle_request(&agent, &cache_root, &req);
                if rep_tx.send(reply).is_err() {
                    break;
                }
                waker_bg.lock().unwrap_or_else(PoisonError::into_inner).wake();
            }
        });
        Self { tx, rx, in_flight: 0, waker }
    }

    /// Updates the UI waker used when background fetches finish.
    pub fn set_waker(&self, waker: Waker) {
        *self.waker.lock().unwrap_or_else(PoisonError::into_inner) = waker;
    }

    /// Queues a remote/cached fetch request.
    pub fn fetch(&mut self, req: DocsRequest) {
        if self.tx.send(req).is_ok() {
            self.in_flight += 1;
        }
    }

    /// Drains any completed replies without blocking.
    pub fn drain(&mut self) -> Vec<DocsReply> {
        let mut out = Vec::new();
        while let Ok(rep) = self.rx.try_recv() {
            self.in_flight = self.in_flight.saturating_sub(1);
            out.push(rep);
        }
        out
    }

    /// Whether at least one request is currently in flight.
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        self.in_flight > 0
    }
}

/// Computes the safe cache file path under `<cache_root>/<repo>/<rel_path>`.
#[cfg(not(target_family = "wasm"))]
fn cache_path(cache_root: &Path, repo: &str, rel_path: &str) -> Option<PathBuf> {
    if repo.is_empty() || !repo.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    let clean = sanitize_doc_path(rel_path)?;
    Some(cache_root.join(repo).join(clean))
}

#[cfg(not(target_family = "wasm"))]
fn read_cache(path: &Path) -> Option<(String, bool)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok();
    let fresh = match (modified, now) {
        (Some(m), Some(n)) => n.saturating_sub(m).as_secs() < CACHE_TTL_SECS,
        _ => false,
    };
    let text = std::fs::read_to_string(path).ok()?;
    Some((text, fresh))
}

#[cfg(not(target_family = "wasm"))]
fn write_cache(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, text);
}

#[cfg(not(target_family = "wasm"))]
fn fetch_remote_text(agent: &ureq::Agent, url: &str) -> Result<String, String> {
    let mut resp = agent.get(url).call().map_err(|e| format!("Could not reach GitHub ({e})"))?;
    let status = resp.status().as_u16();
    if status == 404 {
        return Err("Document not found in repository (HTTP 404)".to_owned());
    }
    if status != 200 {
        return Err(format!("GitHub returned HTTP {status}"));
    }
    let bytes = resp
        .body_mut()
        .with_config()
        .limit(MAX_DOC_BYTES)
        .read_to_vec()
        .map_err(|e| format!("Failed reading document body: {e}"))?;
    String::from_utf8(bytes).map_err(|_| "Document was not valid UTF-8 text".to_owned())
}

#[cfg(not(target_family = "wasm"))]
fn handle_request(agent: &ureq::Agent, cache_root: &Path, req: &DocsRequest) -> DocsReply {
    let Some(clean_path) = sanitize_doc_path(&req.path) else {
        return make_error_reply(req, "Invalid documentation path".to_owned());
    };
    let cached_file = cache_path(cache_root, &req.repo, &clean_path);
    let cached = cached_file.as_deref().and_then(read_cache);

    // 1. Fresh cache hit (unless user explicitly requested Refresh)
    if !req.force_refresh
        && let Some((text, true)) = &cached
    {
        let src = if req.online || req.server.is_some() {
            DocSource::Cached
        } else {
            DocSource::CachedOffline
        };
        return parse_reply_parts(&req.repo, &clean_path, req.is_summary, text, src);
    }

    // 2. Paired emuserver mode: ALWAYS fetch from emuserver (never reach out to GitHub directly).
    if let Some(srv) = &req.server {
        let client = crate::server_client::ServerClient::new(&srv.url, &srv.key);
        return match client.get_doc(&req.repo, &clean_path, req.force_refresh) {
            Ok((text, cache_header)) => {
                if let Some(cp) = &cached_file {
                    write_cache(cp, &text);
                }
                let src = DocSource::from_server_cache_header(&cache_header);
                parse_reply_parts(&req.repo, &clean_path, req.is_summary, &text, src)
            }
            Err(err) => {
                if let Some((text, _)) = cached {
                    parse_reply_parts(
                        &req.repo,
                        &clean_path,
                        req.is_summary,
                        &text,
                        DocSource::CachedOffline,
                    )
                } else {
                    make_error_reply_parts(&req.repo, &clean_path, req.is_summary, err)
                }
            }
        };
    }

    // 3. Offline standalone mode: serve stale cache if available, otherwise clear Offline state.
    if !req.online {
        if let Some((text, _)) = cached {
            return parse_reply_parts(
                &req.repo,
                &clean_path,
                req.is_summary,
                &text,
                DocSource::CachedOffline,
            );
        }
        return if req.is_summary {
            DocsReply::Summary { repo: req.repo.clone(), state: LoadState::Offline }
        } else {
            DocsReply::Document {
                repo: req.repo.clone(),
                path: clean_path,
                state: LoadState::Offline,
            }
        };
    }

    // 4. Online standalone fetch from GitHub raw docs
    let url = raw_doc_url(&req.repo, &clean_path);
    match fetch_remote_text(agent, &url) {
        Ok(text) => {
            if let Some(cp) = &cached_file {
                write_cache(cp, &text);
            }
            parse_reply_parts(&req.repo, &clean_path, req.is_summary, &text, DocSource::Remote)
        }
        Err(err) => {
            // Fall back to stale cached copy if network is unreachable.
            if let Some((text, _)) = cached {
                parse_reply_parts(
                    &req.repo,
                    &clean_path,
                    req.is_summary,
                    &text,
                    DocSource::CachedOffline,
                )
            } else {
                make_error_reply_parts(&req.repo, &clean_path, req.is_summary, err)
            }
        }
    }
}

/// Converts an external/server documentation fetch result (`Ok(markdown)` or `Err(error)`)
/// into a [`DocsReply`] suitable for updating [`DocsState`].
#[must_use]
pub fn reply_from_result(
    repo: &str,
    path: &str,
    is_summary: bool,
    result: Result<&str, &str>,
    cache_header: &str,
) -> DocsReply {
    let Some(clean_path) = sanitize_doc_path(path) else {
        return make_error_reply_parts(repo, path, is_summary, "Invalid documentation path".into());
    };
    match result {
        Ok(text) => {
            let src = DocSource::from_server_cache_header(cache_header);
            parse_reply_parts(repo, &clean_path, is_summary, text, src)
        }
        Err(err) => make_error_reply_parts(repo, &clean_path, is_summary, err.to_owned()),
    }
}

fn parse_reply_parts(
    repo: &str,
    clean_path: &str,
    is_summary: bool,
    text: &str,
    src: DocSource,
) -> DocsReply {
    if is_summary {
        let items = parse_summary(text);
        if items.iter().any(|i| matches!(i, TocItem::Page { .. })) {
            DocsReply::Summary { repo: repo.to_owned(), state: LoadState::Ready(items, src) }
        } else {
            DocsReply::Summary {
                repo: repo.to_owned(),
                state: LoadState::Error("No documentation pages listed in SUMMARY.md".to_owned()),
            }
        }
    } else {
        let blocks = parse_markdown(text);
        DocsReply::Document {
            repo: repo.to_owned(),
            path: clean_path.to_owned(),
            state: LoadState::Ready(blocks, src),
        }
    }
}

fn make_error_reply_parts(repo: &str, path: &str, is_summary: bool, msg: String) -> DocsReply {
    if is_summary {
        DocsReply::Summary { repo: repo.to_owned(), state: LoadState::Error(msg) }
    } else {
        DocsReply::Document {
            repo: repo.to_owned(),
            path: path.to_owned(),
            state: LoadState::Error(msg),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn make_error_reply(req: &DocsRequest, msg: String) -> DocsReply {
    make_error_reply_parts(&req.repo, &req.path, req.is_summary, msg)
}

/// Renders the active `Settings -> Docs` screen (`Systems`, `Topics`, or `Reader`).
#[allow(clippy::too_many_arguments)]
pub fn draw(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    mobile: bool,
    setup: &Setup,
    system_icons: &[Option<Image>],
    scroll_pos: &mut f32,
    follow: bool,
    max_scroll: &mut f32,
    hits: &mut Vec<(Rect, Hit)>,
) {
    let c = &theme.colours;
    canvas.rounded(area, 12.0 * u, c.panel);
    canvas.outline(area, 12.0 * u, 1.0 * u, c.high);

    match &setup.docs.page {
        DocsPage::Systems => draw_systems(
            canvas,
            text,
            theme,
            u,
            area,
            mobile,
            setup,
            system_icons,
            scroll_pos,
            follow,
            max_scroll,
            hits,
        ),
        DocsPage::Topics { repo_idx } => draw_topics(
            canvas, text, theme, u, area, mobile, setup, *repo_idx, scroll_pos, follow, max_scroll,
            hits,
        ),
        DocsPage::Reader { repo_idx, path, title } => draw_reader(
            canvas, text, theme, u, area, mobile, setup, *repo_idx, path, title, scroll_pos,
            max_scroll, hits,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_systems(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    mobile: bool,
    setup: &Setup,
    system_icons: &[Option<Image>],
    scroll_pos: &mut f32,
    follow: bool,
    max_scroll: &mut f32,
    hits: &mut Vec<(Rect, Hit)>,
) {
    let c = &theme.colours;
    let pad = if mobile { 12.0 * u } else { 18.0 * u };
    let header_h = 56.0 * u;
    text.draw(
        canvas,
        (area.x + pad, area.y + 26.0 * u),
        crate::i18n::t("settings.docs.system_docs"),
        18.0 * u,
        Face::Bold,
        c.text,
    );
    let sub_copy = if setup.facts.server_mode {
        crate::i18n::t("settings.docs.served_emuserver")
    } else {
        crate::i18n::t("settings.docs.fetched_github")
    };
    let sub = text.fit(sub_copy, 12.5 * u, Face::Regular, (area.w - pad * 2.0).max(80.0 * u));
    text.draw(canvas, (area.x + pad, area.y + 46.0 * u), &sub, 12.5 * u, Face::Regular, c.dim);
    canvas.fill(Rect::new(area.x + pad, area.y + header_h, area.w - pad * 2.0, 1.0), c.high);

    let list_area = Rect::new(
        area.x + pad,
        area.y + header_h + 10.0 * u,
        (area.w - pad * 2.0).max(120.0 * u),
        (area.h - header_h - 18.0 * u).max(60.0 * u),
    );
    let repos = doc_repos();
    let row_h = if mobile { (58.0 * u).max(48.0) } else { 52.0 * u };
    let gap = 6.0 * u;
    let step = row_h + gap;
    let total_h = repos.len() as f32 * step;
    *max_scroll = (total_h - list_area.h).max(0.0);

    if follow && !setup.sidebar_focus {
        let sel_y = setup.docs.selected as f32 * step;
        if sel_y < *scroll_pos {
            *scroll_pos = sel_y;
        } else if sel_y + row_h > *scroll_pos + list_area.h {
            *scroll_pos = (sel_y + row_h - list_area.h).max(0.0);
        }
    }
    *scroll_pos = scroll_pos.clamp(0.0, *max_scroll);

    canvas.push_scroll_clip(list_area);
    let scrollbar_w = if *max_scroll > 1.0 { 10.0 * u } else { 0.0 };
    let card_w = (list_area.w - scrollbar_w).max(80.0 * u);

    for (idx, repo) in repos.iter().enumerate() {
        let y = list_area.y + idx as f32 * step - *scroll_pos;
        let r = Rect::new(list_area.x, y, card_w, row_h);
        if r.y + r.h < list_area.y || r.y > list_area.y + list_area.h {
            continue;
        }
        let focused = !setup.sidebar_focus && setup.docs.selected == idx;
        canvas.rounded(r, 9.0 * u, if focused { c.high } else { c.raised });
        if focused {
            canvas.outline(r, 9.0 * u, 2.0 * u, c.accent);
        }

        let icon_sz = 26.0 * u;
        let icon_r = Rect::new(r.x + 12.0 * u, r.y + (r.h - icon_sz) * 0.5, icon_sz, icon_sz);
        let mut drew_icon = false;
        if let Some(folder) = repo.folder
            && let Some(sys_idx) = crate::system(folder)
            && let Some(Some(img)) = system_icons.get(sys_idx)
        {
            canvas.image(icon_r, img, 1.0);
            drew_icon = true;
        }
        if !drew_icon {
            text.draw_centred(
                canvas,
                (icon_r.x + icon_r.w * 0.5, icon_r.y + icon_r.h * 0.72),
                ui::LIST,
                18.0 * u,
                Face::Icons,
                c.accent,
            );
        }

        let tx = icon_r.x + icon_r.w + 12.0 * u;
        let right_pad = 36.0 * u;
        let tw = (r.x + r.w - tx - right_pad).max(40.0 * u);
        let title_fit = text.fit(repo.title, 14.5 * u, Face::Bold, tw);
        text.draw(canvas, (tx, r.y + 22.0 * u), &title_fit, 14.5 * u, Face::Bold, c.text);

        let sub_text = format!("emuforge/{}  -  docs/", repo.repo);
        let sub_fit = text.fit(&sub_text, 11.5 * u, Face::Mono, tw);
        text.draw(canvas, (tx, r.y + 40.0 * u), &sub_fit, 11.5 * u, Face::Mono, c.dim);

        text.draw_centred(
            canvas,
            (r.x + r.w - 18.0 * u, r.y + r.h * 0.5 + 5.0 * u),
            ui::CARET_RIGHT,
            14.0 * u,
            Face::Icons,
            if focused { c.accent } else { c.dim },
        );

        let vis_top = r.y.max(list_area.y);
        let vis_bot = (r.y + r.h).min(list_area.y + list_area.h);
        if vis_bot - vis_top >= 12.0 * u {
            hits.push((
                Rect::new(r.x, vis_top, r.w, vis_bot - vis_top),
                Hit::Docs(DocsHit::OpenRepo(idx)),
            ));
        }
    }
    canvas.pop_clip();
    draw_scrollbar(canvas, list_area, *scroll_pos, *max_scroll, total_h, theme, u);
}

#[allow(clippy::too_many_arguments)]
fn draw_topics(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    mobile: bool,
    setup: &Setup,
    repo_idx: usize,
    scroll_pos: &mut f32,
    follow: bool,
    max_scroll: &mut f32,
    hits: &mut Vec<(Rect, Hit)>,
) {
    let c = &theme.colours;
    let repos = doc_repos();
    let Some(repo) = repos.get(repo_idx) else { return };
    let pad = if mobile { 12.0 * u } else { 18.0 * u };

    let header_h = draw_header_bar(
        canvas,
        text,
        theme,
        u,
        area,
        pad,
        repo.title,
        &format!("emuforge/{}", repo.repo),
        None,
        setup.docs.reader_btn,
        !setup.sidebar_focus,
        hits,
    );

    let body = Rect::new(
        area.x + pad,
        area.y + header_h + 10.0 * u,
        (area.w - pad * 2.0).max(120.0 * u),
        (area.h - header_h - 18.0 * u).max(60.0 * u),
    );

    match setup.docs.tocs.get(repo.repo) {
        None | Some(LoadState::Loading) => {
            *max_scroll = 0.0;
            *scroll_pos = 0.0;
            let loading_msg = if setup.facts.server_mode {
                format!("Fetching emuforge/{} docs/SUMMARY.md from emuserver", repo.repo)
            } else {
                format!("Fetching docs/SUMMARY.md from github.com/emuforge/{}", repo.repo)
            };
            draw_status_card(
                canvas,
                text,
                theme,
                u,
                body,
                crate::i18n::t("settings.docs.loading"),
                &loading_msg,
                false,
                hits,
            );
        }
        Some(LoadState::Offline) => {
            *max_scroll = 0.0;
            *scroll_pos = 0.0;
            draw_status_card(
                canvas,
                text,
                theme,
                u,
                body,
                crate::i18n::t("settings.docs.offline"),
                crate::i18n::t("settings.docs.offline_toc_msg"),
                true,
                hits,
            );
        }
        Some(LoadState::Error(err)) => {
            *max_scroll = 0.0;
            *scroll_pos = 0.0;
            draw_status_card(
                canvas,
                text,
                theme,
                u,
                body,
                crate::i18n::t("settings.docs.could_not_load"),
                err,
                true,
                hits,
            );
        }
        Some(LoadState::Ready(items, src)) => {
            let row_h = if mobile { (46.0 * u).max(42.0) } else { 40.0 * u };
            let sec_h = 28.0 * u;
            let gap = 5.0 * u;
            let mut layout_y = 0.0f32;
            let mut positions = Vec::with_capacity(items.len());
            let mut page_counter = 0usize;
            for item in items {
                match item {
                    TocItem::Section(_) => {
                        if layout_y > 0.0 {
                            layout_y += 8.0 * u;
                        }
                        positions.push((layout_y, sec_h, None));
                        layout_y += sec_h + 2.0 * u;
                    }
                    TocItem::Page { .. } => {
                        positions.push((layout_y, row_h, Some(page_counter)));
                        page_counter += 1;
                        layout_y += row_h + gap;
                    }
                }
            }
            // Source footer line
            let total_h = layout_y + 26.0 * u;
            *max_scroll = (total_h - body.h).max(0.0);

            if follow
                && !setup.sidebar_focus
                && setup.docs.reader_btn.is_none()
                && let Some(&(sy, sh, _)) =
                    positions.iter().find(|&&(_, _, pi)| pi == Some(setup.docs.selected))
            {
                if sy < *scroll_pos {
                    *scroll_pos = sy;
                } else if sy + sh > *scroll_pos + body.h {
                    *scroll_pos = (sy + sh - body.h).max(0.0);
                }
            }
            *scroll_pos = scroll_pos.clamp(0.0, *max_scroll);

            canvas.push_scroll_clip(body);
            let scrollbar_w = if *max_scroll > 1.0 { 10.0 * u } else { 0.0 };
            let col_w = (body.w - scrollbar_w).max(80.0 * u);

            for (item, &(iy, ih, page_idx)) in items.iter().zip(&positions) {
                let y = body.y + iy - *scroll_pos;
                if y + ih < body.y || y > body.y + body.h {
                    continue;
                }
                match item {
                    TocItem::Section(title) => {
                        let up = title.to_ascii_uppercase();
                        let fit = text.fit(&up, 11.5 * u, Face::Bold, col_w);
                        text.draw(
                            canvas,
                            (body.x + 4.0 * u, y + 19.0 * u),
                            &fit,
                            11.5 * u,
                            Face::Bold,
                            c.accent,
                        );
                    }
                    TocItem::Page { title, path, indent } => {
                        let pidx = page_idx.unwrap_or(0);
                        let left_off = f32::from(*indent) * 18.0 * u;
                        let r =
                            Rect::new(body.x + left_off, y, (col_w - left_off).max(80.0 * u), ih);
                        let focused = !setup.sidebar_focus
                            && setup.docs.reader_btn.is_none()
                            && setup.docs.selected == pidx;
                        canvas.rounded(r, 8.0 * u, if focused { c.high } else { c.raised });
                        if focused {
                            canvas.outline(r, 8.0 * u, 2.0 * u, c.accent);
                        }
                        let show_path = r.w >= 360.0 * u;
                        let path_w = if show_path {
                            (text.width(path, 11.0 * u, Face::Mono) + 12.0 * u).min(r.w * 0.36)
                        } else {
                            0.0
                        };
                        let title_w = (r.w - 36.0 * u - path_w).max(60.0 * u);
                        let tfit = text.fit(title, 13.5 * u, Face::Bold, title_w);
                        text.draw(
                            canvas,
                            (r.x + 12.0 * u, r.y + r.h * 0.5 + 4.5 * u),
                            &tfit,
                            13.5 * u,
                            Face::Bold,
                            c.text,
                        );
                        if show_path {
                            let pfit = text.fit(path, 11.0 * u, Face::Mono, path_w);
                            let pw = text.width(&pfit, 11.0 * u, Face::Mono);
                            text.draw(
                                canvas,
                                (r.x + r.w - 28.0 * u - pw, r.y + r.h * 0.5 + 4.0 * u),
                                &pfit,
                                11.0 * u,
                                Face::Mono,
                                c.dim,
                            );
                        }
                        text.draw_centred(
                            canvas,
                            (r.x + r.w - 14.0 * u, r.y + r.h * 0.5 + 4.5 * u),
                            ui::CARET_RIGHT,
                            13.0 * u,
                            Face::Icons,
                            if focused { c.accent } else { c.dim },
                        );

                        let vis_top = r.y.max(body.y);
                        let vis_bot = (r.y + r.h).min(body.y + body.h);
                        if vis_bot - vis_top >= 12.0 * u {
                            hits.push((
                                Rect::new(r.x, vis_top, r.w, vis_bot - vis_top),
                                Hit::Docs(DocsHit::OpenPage(pidx)),
                            ));
                        }
                    }
                }
            }
            let foot_y = body.y + layout_y + 16.0 * u - *scroll_pos;
            if foot_y >= body.y && foot_y <= body.y + body.h + 16.0 * u {
                let note = format!("Source: {}", src.label());
                text.draw(canvas, (body.x + 4.0 * u, foot_y), &note, 11.0 * u, Face::Mono, c.dim);
            }
            canvas.pop_clip();
            draw_scrollbar(canvas, body, *scroll_pos, *max_scroll, total_h, theme, u);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_reader(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    mobile: bool,
    setup: &Setup,
    repo_idx: usize,
    path: &str,
    title: &str,
    scroll_pos: &mut f32,
    max_scroll: &mut f32,
    hits: &mut Vec<(Rect, Hit)>,
) {
    let c = &theme.colours;
    let repos = doc_repos();
    let Some(repo) = repos.get(repo_idx) else { return };
    let pad = if mobile { 12.0 * u } else { 18.0 * u };

    let key = DocsState::doc_key(repo.repo, path);
    let badge = match setup.docs.docs.get(&key) {
        Some(LoadState::Ready(_, src)) => Some(src.label()),
        _ => None,
    };

    let header_h = draw_header_bar(
        canvas,
        text,
        theme,
        u,
        area,
        pad,
        title,
        &format!("emuforge/{}/docs/{path}", repo.repo),
        badge,
        setup.docs.reader_btn,
        !setup.sidebar_focus,
        hits,
    );

    let body = Rect::new(
        area.x + pad,
        area.y + header_h + 10.0 * u,
        (area.w - pad * 2.0).max(120.0 * u),
        (area.h - header_h - 18.0 * u).max(60.0 * u),
    );

    match setup.docs.docs.get(&key) {
        None | Some(LoadState::Loading) => {
            *max_scroll = 0.0;
            *scroll_pos = 0.0;
            let loading_msg = if setup.facts.server_mode {
                format!("Fetching emuforge/{} docs/{path} from emuserver", repo.repo)
            } else {
                format!("Fetching docs/{path} from github.com/emuforge/{}", repo.repo)
            };
            draw_status_card(
                canvas,
                text,
                theme,
                u,
                body,
                crate::i18n::t("settings.docs.loading_doc"),
                &loading_msg,
                false,
                hits,
            );
        }
        Some(LoadState::Offline) => {
            *max_scroll = 0.0;
            *scroll_pos = 0.0;
            draw_status_card(
                canvas,
                text,
                theme,
                u,
                body,
                crate::i18n::t("settings.docs.offline"),
                crate::i18n::t("settings.docs.offline_doc_msg"),
                true,
                hits,
            );
        }
        Some(LoadState::Error(err)) => {
            *max_scroll = 0.0;
            *scroll_pos = 0.0;
            draw_status_card(
                canvas,
                text,
                theme,
                u,
                body,
                crate::i18n::t("settings.docs.could_not_load_doc"),
                err,
                true,
                hits,
            );
        }
        Some(LoadState::Ready(blocks, _)) => {
            let scrollbar_w = 12.0 * u;
            let content_w = (body.w - scrollbar_w - 8.0 * u).max(120.0 * u);
            let laid_out = layout_markdown(text, blocks, content_w, u);
            let total_h = laid_out.total_h + 24.0 * u;
            *max_scroll = (total_h - body.h).max(0.0);
            *scroll_pos = scroll_pos.clamp(0.0, *max_scroll);

            canvas.push_scroll_clip(body);
            for item in &laid_out.items {
                let y = body.y + item.y - *scroll_pos;
                if y + item.h < body.y - 8.0 * u || y > body.y + body.h + 8.0 * u {
                    continue;
                }
                match &item.kind {
                    DrawMd::Rule => {
                        canvas.fill(Rect::new(body.x, y + 6.0 * u, content_w, 1.0), c.high);
                    }
                    DrawMd::CodeBox { lines } => {
                        let box_r = Rect::new(body.x, y, content_w, item.h);
                        canvas.rounded(box_r, 8.0 * u, c.raised);
                        canvas.outline(box_r, 8.0 * u, 1.0, c.high);
                        let mut ly = y + 19.0 * u;
                        for line in lines {
                            let fit = text.fit(line, 12.0 * u, Face::Mono, content_w - 20.0 * u);
                            text.draw(
                                canvas,
                                (body.x + 10.0 * u, ly),
                                &fit,
                                12.0 * u,
                                Face::Mono,
                                c.text,
                            );
                            ly += 17.0 * u;
                        }
                    }
                    DrawMd::Callout { label, lines } => {
                        let box_r = Rect::new(body.x, y, content_w, item.h);
                        canvas.rounded(box_r, 8.0 * u, c.raised);
                        canvas.fill(
                            Rect::new(body.x, y + 4.0 * u, 3.5 * u, item.h - 8.0 * u),
                            c.accent,
                        );
                        let mut ly = y + 18.0 * u;
                        if !label.is_empty() {
                            text.draw(
                                canvas,
                                (body.x + 14.0 * u, ly),
                                label,
                                11.5 * u,
                                Face::Bold,
                                c.accent,
                            );
                            ly += 18.0 * u;
                        }
                        for line in lines {
                            text.draw(
                                canvas,
                                (body.x + 14.0 * u, ly),
                                line,
                                13.0 * u,
                                Face::Regular,
                                c.text,
                            );
                            ly += 19.0 * u;
                        }
                    }
                    DrawMd::Text { x_off, size, face, accent, dim, marker, lines, underline } => {
                        let color = if *accent {
                            c.accent
                        } else if *dim {
                            c.dim
                        } else {
                            c.text
                        };
                        let line_h = *size * 1.42;
                        let mut ly = y + *size;
                        if let Some(m) = marker {
                            text.draw(
                                canvas,
                                (body.x + *x_off - 16.0 * u, ly),
                                m,
                                *size,
                                Face::Bold,
                                c.accent,
                            );
                        }
                        for line in lines {
                            text.draw(canvas, (body.x + *x_off, ly), line, *size, *face, color);
                            ly += line_h;
                        }
                        if *underline {
                            canvas.fill(
                                Rect::new(body.x, y + item.h - 4.0 * u, content_w, 1.0),
                                c.high,
                            );
                        }
                    }
                    DrawMd::Table { headers, rows } => {
                        let box_r = Rect::new(body.x, y, content_w, item.h);
                        canvas.rounded(box_r, 8.0 * u, c.raised);
                        canvas.outline(box_r, 8.0 * u, 1.0, c.high);
                        let cols = headers.len().max(1);
                        let col_w = (content_w - 16.0 * u) / cols as f32;
                        let row_h = 24.0 * u;
                        for (ci, h) in headers.iter().enumerate() {
                            let cx = body.x + 8.0 * u + ci as f32 * col_w;
                            let fit =
                                text.fit(h, 11.5 * u, Face::Bold, (col_w - 8.0 * u).max(20.0));
                            text.draw(
                                canvas,
                                (cx, y + 17.0 * u),
                                &fit,
                                11.5 * u,
                                Face::Bold,
                                c.accent,
                            );
                        }
                        canvas.fill(
                            Rect::new(body.x + 6.0 * u, y + row_h, content_w - 12.0 * u, 1.0),
                            c.high,
                        );
                        for (ri, row) in rows.iter().enumerate() {
                            let ry = y + row_h + (ri as f32 + 1.0) * row_h - 6.0 * u;
                            for (ci, cell) in row.iter().take(cols).enumerate() {
                                let cx = body.x + 8.0 * u + ci as f32 * col_w;
                                let fit = text.fit(
                                    cell,
                                    11.5 * u,
                                    Face::Regular,
                                    (col_w - 8.0 * u).max(20.0),
                                );
                                text.draw(canvas, (cx, ry), &fit, 11.5 * u, Face::Regular, c.text);
                            }
                        }
                    }
                }
            }
            canvas.pop_clip();
            draw_scrollbar(canvas, body, *scroll_pos, *max_scroll, total_h, theme, u);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_header_bar(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    pad: f32,
    title: &str,
    subtitle: &str,
    badge: Option<&str>,
    focused_btn: Option<usize>,
    content_active: bool,
    hits: &mut Vec<(Rect, Hit)>,
) -> f32 {
    let c = &theme.colours;
    let btn_h = (38.0 * u).max(38.0);
    let top_y = area.y + 12.0 * u;

    // Back button (slot 0)
    let back_lbl = crate::i18n::t("common.back");
    let back_w = (text.width(back_lbl, 12.5 * u, Face::Bold) + 34.0 * u).max(74.0 * u);
    let back_r = Rect::new(area.x + pad, top_y, back_w, btn_h);
    let f0 = content_active && focused_btn == Some(0);
    canvas.rounded(back_r, 8.0 * u, if f0 { c.accent } else { c.raised });
    if f0 {
        canvas.outline(back_r, 8.0 * u, 2.0 * u, c.text);
    }
    let fg0 = if f0 { c.on_accent } else { c.text };
    let text_mid = back_r.y + btn_h * 0.5 + 4.5 * u;
    text.draw(
        canvas,
        (back_r.x + 10.0 * u, text_mid + 0.5 * u),
        ui::ARROW_LEFT,
        13.0 * u,
        Face::Icons,
        fg0,
    );
    text.draw(canvas, (back_r.x + 28.0 * u, text_mid), back_lbl, 12.5 * u, Face::Bold, fg0);
    hits.push((back_r, Hit::Docs(DocsHit::Back)));

    // Right-side buttons: Refresh (slot 1) and GitHub (slot 2)
    let ref_lbl = crate::i18n::t("settings.docs.refresh");
    let web_w = (text.width("GitHub", 12.0 * u, Face::Bold) + 22.0 * u).max(68.0 * u);
    let ref_w = (text.width(ref_lbl, 12.0 * u, Face::Bold) + 22.0 * u).max(74.0 * u);
    let web_r = Rect::new(area.x + area.w - pad - web_w, top_y, web_w, btn_h);
    let ref_r = Rect::new(web_r.x - 8.0 * u - ref_w, top_y, ref_w, btn_h);

    for (slot, r, lbl, hit) in
        [(1usize, ref_r, ref_lbl, DocsHit::Refresh), (2usize, web_r, "GitHub", DocsHit::OpenWeb)]
    {
        let f = content_active && focused_btn == Some(slot);
        canvas.rounded(r, 8.0 * u, if f { c.accent } else { c.raised });
        if f {
            canvas.outline(r, 8.0 * u, 2.0 * u, c.text);
        }
        text.draw_centred(
            canvas,
            (r.x + r.w * 0.5, r.y + btn_h * 0.5 + 4.2 * u),
            lbl,
            12.0 * u,
            Face::Bold,
            if f { c.on_accent } else { c.text },
        );
        hits.push((r, Hit::Docs(hit)));
    }

    // Title + subtitle below button strip
    let title_y = top_y + btn_h + 22.0 * u;
    let badge_w = badge.map_or(0.0, |b| text.width(b, 10.5 * u, Face::MonoBold) + 18.0 * u);
    let title_room = (area.w - pad * 2.0 - badge_w - 8.0 * u).max(80.0 * u);
    let tfit = text.fit(title, 17.0 * u, Face::Bold, title_room);
    text.draw(canvas, (area.x + pad, title_y), &tfit, 17.0 * u, Face::Bold, c.text);

    if let Some(b) = badge {
        let br = Rect::new(area.x + area.w - pad - badge_w, title_y - 16.0 * u, badge_w, 21.0 * u);
        canvas.rounded(br, 6.0 * u, c.raised);
        canvas.outline(br, 6.0 * u, 1.0, c.high);
        text.draw_centred(
            canvas,
            (br.x + br.w * 0.5, br.y + 14.0 * u),
            b,
            10.5 * u,
            Face::MonoBold,
            c.accent,
        );
    }

    let sub_y = title_y + 18.0 * u;
    let sfit = text.fit(subtitle, 11.5 * u, Face::Mono, (area.w - pad * 2.0).max(80.0 * u));
    text.draw(canvas, (area.x + pad, sub_y), &sfit, 11.5 * u, Face::Mono, c.dim);

    let sep_y = sub_y + 10.0 * u;
    canvas.fill(Rect::new(area.x + pad, sep_y, area.w - pad * 2.0, 1.0), c.high);
    sep_y - area.y
}

#[allow(clippy::too_many_arguments)]
fn draw_status_card(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    body: Rect,
    heading: &str,
    message: &str,
    show_retry: bool,
    hits: &mut Vec<(Rect, Hit)>,
) {
    let c = &theme.colours;
    let retry_h = (38.0 * u).max(38.0);
    let card_h = if show_retry { 164.0 * u } else { 104.0 * u };
    let card = Rect::new(body.x, body.y + 6.0 * u, body.w, card_h.min(body.h));
    canvas.rounded(card, 10.0 * u, c.raised);
    canvas.outline(card, 10.0 * u, 1.0, c.high);
    let pad = 16.0 * u;
    text.draw(canvas, (card.x + pad, card.y + 30.0 * u), heading, 16.0 * u, Face::Bold, c.text);
    let mut y = card.y + 54.0 * u;
    for line in text.wrap(message, 13.0 * u, Face::Regular, (card.w - pad * 2.0).max(80.0 * u), 3) {
        text.draw(canvas, (card.x + pad, y), &line, 13.0 * u, Face::Regular, c.dim);
        y += 19.0 * u;
    }
    if show_retry && y + retry_h + 6.0 * u <= card.y + card.h {
        let retry_r = Rect::new(card.x + pad, y + 6.0 * u, (108.0 * u).max(96.0), retry_h);
        canvas.rounded(retry_r, 8.0 * u, c.accent);
        text.draw_centred(
            canvas,
            (retry_r.x + retry_r.w * 0.5, retry_r.y + retry_h * 0.5 + 4.5 * u),
            crate::i18n::t("common.try_again"),
            12.5 * u,
            Face::Bold,
            c.on_accent,
        );
        hits.push((retry_r, Hit::Docs(DocsHit::Refresh)));
    }
}

fn draw_scrollbar(
    canvas: &mut Canvas<'_>,
    area: Rect,
    scroll_pos: f32,
    max_scroll: f32,
    total_h: f32,
    theme: &Theme,
    u: f32,
) {
    if max_scroll <= 1.0 || total_h <= area.h {
        return;
    }
    let c = &theme.colours;
    let track_w = 5.0 * u;
    let track = Rect::new(area.x + area.w - track_w, area.y + 2.0 * u, track_w, area.h - 4.0 * u);
    canvas.rounded(track, track_w * 0.5, c.raised);
    let frac = (area.h / total_h).clamp(0.08, 1.0);
    let thumb_h = (track.h * frac).max(24.0 * u);
    let t = (scroll_pos / max_scroll).clamp(0.0, 1.0);
    let thumb = Rect::new(track.x, track.y + t * (track.h - thumb_h), track_w, thumb_h);
    canvas.rounded(thumb, track_w * 0.5, c.accent);
}

struct LaidOutMd {
    items: Vec<LaidOutItem>,
    total_h: f32,
}

struct LaidOutItem {
    y: f32,
    h: f32,
    kind: DrawMd,
}

enum DrawMd {
    Rule,
    CodeBox {
        lines: Vec<String>,
    },
    Callout {
        label: String,
        lines: Vec<String>,
    },
    Text {
        x_off: f32,
        size: f32,
        face: Face,
        accent: bool,
        dim: bool,
        marker: Option<String>,
        lines: Vec<String>,
        underline: bool,
    },
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
}

fn layout_markdown(text: &Text, blocks: &[MdBlock], width: f32, u: f32) -> LaidOutMd {
    let mut items = Vec::with_capacity(blocks.len());
    let mut y = 4.0 * u;

    for block in blocks {
        match block {
            MdBlock::Rule => {
                let h = 14.0 * u;
                items.push(LaidOutItem { y, h, kind: DrawMd::Rule });
                y += h + 6.0 * u;
            }
            MdBlock::Heading { level, text: heading } => {
                if y > 8.0 * u {
                    y += if *level <= 2 { 10.0 * u } else { 6.0 * u };
                }
                let size = match level {
                    1 => 20.0 * u,
                    2 => 16.5 * u,
                    3 => 14.5 * u,
                    _ => 13.5 * u,
                };
                let lines = text.wrap(heading, size, Face::Bold, width, 4);
                let underline = *level <= 2;
                let h = lines.len().max(1) as f32 * size * 1.42
                    + if underline { 10.0 * u } else { 4.0 * u };
                items.push(LaidOutItem {
                    y,
                    h,
                    kind: DrawMd::Text {
                        x_off: 0.0,
                        size,
                        face: Face::Bold,
                        accent: *level == 1,
                        dim: false,
                        marker: None,
                        lines,
                        underline,
                    },
                });
                y += h + 6.0 * u;
            }
            MdBlock::Paragraph(body) => {
                let size = 13.5 * u;
                let lines = text.wrap(body, size, Face::Regular, width, 64);
                let h = lines.len().max(1) as f32 * size * 1.42;
                items.push(LaidOutItem {
                    y,
                    h,
                    kind: DrawMd::Text {
                        x_off: 0.0,
                        size,
                        face: Face::Regular,
                        accent: false,
                        dim: false,
                        marker: None,
                        lines,
                        underline: false,
                    },
                });
                y += h + 10.0 * u;
            }
            MdBlock::ListItem { indent, marker, text: body } => {
                let size = 13.5 * u;
                let x_off = 20.0 * u + f32::from(*indent) * 16.0 * u;
                let lines = text.wrap(body, size, Face::Regular, (width - x_off).max(60.0 * u), 32);
                let h = lines.len().max(1) as f32 * size * 1.42;
                items.push(LaidOutItem {
                    y,
                    h,
                    kind: DrawMd::Text {
                        x_off,
                        size,
                        face: Face::Regular,
                        accent: false,
                        dim: false,
                        marker: Some(marker.clone()),
                        lines,
                        underline: false,
                    },
                });
                y += h + 5.0 * u;
            }
            MdBlock::Callout { label, text: body } => {
                let lines =
                    text.wrap(body, 13.0 * u, Face::Regular, (width - 26.0 * u).max(60.0 * u), 32);
                let header_extra = if label.is_empty() { 0.0 } else { 18.0 * u };
                let h = 16.0 * u + header_extra + lines.len().max(1) as f32 * 19.0 * u;
                items.push(LaidOutItem {
                    y,
                    h,
                    kind: DrawMd::Callout { label: label.clone(), lines },
                });
                y += h + 10.0 * u;
            }
            MdBlock::Code(code_lines) => {
                let shown: Vec<String> = code_lines.iter().take(120).cloned().collect();
                let h = 18.0 * u + shown.len().max(1) as f32 * 17.0 * u;
                items.push(LaidOutItem { y, h, kind: DrawMd::CodeBox { lines: shown } });
                y += h + 10.0 * u;
            }
            MdBlock::Table { headers, rows } => {
                let row_h = 24.0 * u;
                let h = (rows.len() + 1) as f32 * row_h + 10.0 * u;
                items.push(LaidOutItem {
                    y,
                    h,
                    kind: DrawMd::Table { headers: headers.clone(), rows: rows.clone() },
                });
                y += h + 10.0 * u;
            }
        }
    }

    LaidOutMd { items, total_h: y }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_summary_sections_and_nested_hw_docs() {
        let sample = "\
# Summary

[at00emu](README.md)

# Design

- [Architecture](architecture.md)
- [How it was made](how-it-was-made.md)

# Hardware and formats

- [The hardware](hw/README.md)
  - [TIA (video, sound, inputs)](hw/tia.md)
  - [Bad traversal](../secret.md)
  - [External](https://example.com/a.md)
";
        let items = parse_summary(sample);
        assert_eq!(
            items,
            vec![
                TocItem::Page { title: "at00emu".into(), path: "README.md".into(), indent: 0 },
                TocItem::Section("Design".into()),
                TocItem::Page {
                    title: "Architecture".into(),
                    path: "architecture.md".into(),
                    indent: 0,
                },
                TocItem::Page {
                    title: "How it was made".into(),
                    path: "how-it-was-made.md".into(),
                    indent: 0,
                },
                TocItem::Section("Hardware and formats".into()),
                TocItem::Page {
                    title: "The hardware".into(),
                    path: "hw/README.md".into(),
                    indent: 0,
                },
                TocItem::Page {
                    title: "TIA (video, sound, inputs)".into(),
                    path: "hw/tia.md".into(),
                    indent: 1,
                },
            ]
        );
    }

    #[test]
    fn parses_markdown_headings_lists_callouts_code_and_tables() {
        let md = "\
# How it was made

Built with **Rust** and [forge](https://github.com/emuforge/forge).

> [!NOTE]
> Game files stay on disk.

- First `item`
  - Nested item

```rust
fn main() {}
```

| Chip | Clock |
|---|---|
| 6507 | 1.19 MHz |
";
        let blocks = parse_markdown(md);
        assert!(
            matches!(&blocks[0], MdBlock::Heading { level: 1, text } if text == "How it was made")
        );
        assert!(matches!(&blocks[1], MdBlock::Paragraph(p) if p == "Built with Rust and forge."));
        assert!(
            matches!(&blocks[2], MdBlock::Callout { label, text } if label == "NOTE" && text == "Game files stay on disk.")
        );
        assert!(
            matches!(&blocks[3], MdBlock::ListItem { indent: 0, text, .. } if text == "First item")
        );
        assert!(
            matches!(&blocks[4], MdBlock::ListItem { indent: 1, text, .. } if text == "Nested item")
        );
        assert!(matches!(&blocks[5], MdBlock::Code(lines) if lines == &["fn main() {}"]));
        assert!(
            matches!(&blocks[6], MdBlock::Table { headers, rows } if headers == &["Chip", "Clock"] && rows.len() == 1)
        );
    }

    #[test]
    fn sanitize_rejects_traversal_and_non_markdown() {
        assert_eq!(sanitize_doc_path("hw/tia.md"), Some("hw/tia.md".into()));
        assert_eq!(
            sanitize_doc_path("./how-it-was-made.md#top"),
            Some("how-it-was-made.md".into())
        );
        assert_eq!(sanitize_doc_path("../Cargo.toml"), None);
        assert_eq!(sanitize_doc_path("/etc/passwd.md"), None);
        assert_eq!(sanitize_doc_path("https://example.com/a.md"), None);
        assert_eq!(sanitize_doc_path("image.png"), None);
    }

    #[test]
    fn doc_repos_includes_frontend_emuserver_and_all_catalog_emulators() {
        let repos = doc_repos();
        assert_eq!(repos.len(), CATALOG.len() + 2);
        assert_eq!(repos[0].repo, "frontend");
        assert_eq!(repos[1].repo, "emuserver");
        assert!(repos.iter().any(|r| r.repo == "at00emu"));
        assert!(repos.iter().any(|r| r.repo == "nx2emu"));
        assert_eq!(
            site_docs_url("emuserver"),
            "https://github.com/emuforge/emuserver/tree/main/docs"
        );
        assert_eq!(
            raw_doc_url("at00emu", "hw/tia.md"),
            "https://raw.githubusercontent.com/emuforge/at00emu/main/docs/hw/tia.md"
        );
    }

    #[test]
    fn reply_from_result_maps_server_cache_headers_and_errors() {
        let toc = reply_from_result(
            "at00emu",
            "SUMMARY.md",
            true,
            Ok("# Design\n- [How it was made](how-it-was-made.md)\n"),
            "hit",
        );
        assert!(matches!(
            toc,
            DocsReply::Summary { repo, state: LoadState::Ready(items, DocSource::Cached) }
            if repo == "at00emu" && items.len() == 2
        ));

        let doc = reply_from_result(
            "at00emu",
            "how-it-was-made.md",
            false,
            Ok("# Title\n\nBody text."),
            "miss",
        );
        assert!(matches!(
            doc,
            DocsReply::Document { state: LoadState::Ready(blocks, DocSource::Server), .. }
            if blocks.len() == 2
        ));

        let stale =
            reply_from_result("at00emu", "hw/tia.md", false, Ok("# TIA\n\nCached."), "stale");
        assert!(matches!(
            stale,
            DocsReply::Document { state: LoadState::Ready(_, DocSource::CachedOffline), .. }
        ));

        let err = reply_from_result("at00emu", "hw/tia.md", false, Err("HTTP 502"), "");
        assert!(
            matches!(err, DocsReply::Document { state: LoadState::Error(msg), .. } if msg == "HTTP 502")
        );
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn offline_cache_serves_cached_docs_and_reports_offline_when_missing() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let agent = ureq::Agent::new_with_defaults();
        let req_miss = DocsRequest {
            repo: "at00emu".into(),
            path: "SUMMARY.md".into(),
            is_summary: true,
            online: false,
            force_refresh: false,
            server: None,
        };
        let reply = handle_request(&agent, tmp.path(), &req_miss);
        assert!(matches!(reply, DocsReply::Summary { state: LoadState::Offline, .. }));

        // Pre-populate disk cache and verify offline read serves CachedOffline.
        let cp = cache_path(tmp.path(), "at00emu", "how-it-was-made.md").expect("cache path");
        write_cache(&cp, "# Cached Doc\n\nOffline content.");
        let req_hit = DocsRequest {
            repo: "at00emu".into(),
            path: "how-it-was-made.md".into(),
            is_summary: false,
            online: false,
            force_refresh: false,
            server: None,
        };
        let reply = handle_request(&agent, tmp.path(), &req_hit);
        assert!(matches!(
            reply,
            DocsReply::Document { state: LoadState::Ready(blocks, DocSource::CachedOffline), .. }
            if !blocks.is_empty()
        ));
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn paired_server_fetches_docs_from_emuserver_instead_of_github() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let tmp = tempfile::tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            assert!(req.starts_with("GET /api/docs/at00emu/SUMMARY.md "), "got: {req}");
            assert!(
                req.to_ascii_lowercase().contains("authorization: bearer efk_srv_docs"),
                "got: {req}"
            );
            let body = "# Guide\n- [Overview](README.md)\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/markdown; charset=utf-8\r\nX-Docs-Cache: miss\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).unwrap();
            let _ = sock.flush();
            let _ = sock.shutdown(std::net::Shutdown::Write);
        });

        let agent = ureq::Agent::new_with_defaults();
        let req = DocsRequest {
            repo: "at00emu".into(),
            path: "SUMMARY.md".into(),
            is_summary: true,
            online: false, // Even if direct internet lookups are off, paired server still serves docs.
            force_refresh: false,
            server: Some(DocsServer { url: format!("http://{addr}"), key: "efk_srv_docs".into() }),
        };
        let reply = handle_request(&agent, tmp.path(), &req);
        assert!(matches!(
            reply,
            DocsReply::Summary { repo, state: LoadState::Ready(items, DocSource::Server) }
            if repo == "at00emu" && items.len() == 2
        ));
        handle.join().unwrap();
    }
}
