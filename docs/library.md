# Library, metadata and artwork

emuforge treats your ROM folders as strictly read-only. It never moves, renames, alters, or
uploads game files.

## Scanning, hashing, and version grouping

- **Immediate listing:** files matching any recognized extension appear as soon as a folder is
  added. A background thread computes content hashes (ignoring cartridge headers where appropriate,
  such as iNES headers on NES) and inspects disc headers (such as Mega CD and Xbox certificates)
  so games are identified accurately even when filenames vary.
- **Cached in SQLite:** results are stored in `library.sqlite` so each ROM is hashed once, and
  large libraries (10,000+ titles) render from O(1) cached view indices without re-scanning on
  every frame.
- **Automatic version grouping:** regional releases, revisions, and alternate dumps of the same
  title are grouped into a single library entry. Pressing **Play** launches your last-played
  version (or falls back to your preferred region order in **Settings -> Library**, defaulting to
  World, USA, Europe, Japan). Press **X** / **C** / **Versions** to pick another revision or core.

## Metadata and artwork providers

When online lookups are enabled (`online = on` in `settings.txt`), emuforge fetches metadata and
resized artwork for titles as they come into view and caches everything locally in `library.sqlite`
and `pictures/`. You can also trigger a bulk scan for unscraped titles from **Scan Missing Title
Metadata** in **Settings -> Library**, per-system folder pages (**Settings -> Library -> System**),
or the top of **Settings -> Metadata**. Setting `online = off` sends zero network requests.

| Provider | What is sent | What is cached |
|---|---|---|
| [emuforge hub](https://emuforge.org/hub/api/v1/emulators.json) | Emulator title lists (once per day per active system) | Compatibility stage, screenshots from verified runs, and emulator docs links |
| [REG-Vault](https://regvault.org) | Cartridge MD5 or title name | Synopses, cover art, release year, developer, genres, and player counts |
| [Hasheous](https://hasheous.org) | Cartridge MD5 (for titles not in local lists) | Canonical dump name, region, and year |
| [IGDB](https://www.igdb.com) *(optional personal credentials)* | Title search | Descriptions, genres, dates, and covers |
| [SteamGridDB API v2](https://www.steamgriddb.com/api/v2) *(optional personal API key)* | Canonical title name | Safe-for-work widescreen Hero banners, transparent title Logos, and 2:3 Grids |

Daily rate budgets and backoff keep requests well within provider limits. Titles flagged for adult
content never fetch or display artwork.

## Player overrides and custom artwork

Player edits are stored separately in the `meta_player` table so automatic metadata refreshes never
overwrite your customizations:

- **Edit Metadata:** edit display title, synopsis, developer, year, or genre locally.
- **Re-search Metadata:** pick an alternate provider match if a dump matched the wrong entry.
- **Change Artwork:** open the multi-provider artwork picker to browse **Cover / Grid**,
  **Hero Banner**, and **Title Logo** galleries, import a local PNG/JPEG/WebP file, or hide/reset
  any slot cleanly.
