# Library, metadata and artwork

emuforge treats your ROM folders as strictly read-only. It never moves, renames, alters, or
uploads game files. **Add ROM Folder** accepts both multi-console root folders (such as `roms/`
containing `nes/`, `snes/`, `psx/`) and direct per-console folders (such as `cdgames/psx`,
`roms/nes`, subfolders inside a console folder like `psx/RPGs`, or custom-named folders with
unambiguous console ROM extensions), without extracting archives during folder detection.

## Scanning, hashing, and version grouping

- **Two-pass identification (fast name match, then deep scan):** files matching any recognized
  extension appear as soon as a folder is added. Pass 1 matches clean retail filenames against
  emuforge's offline title lists and cached hub catalogs in milliseconds with zero ROM
  decompression, persisting matches immediately to `library.sqlite`. Pass 2 deep-scans only
  unmatched, non-retail (beta/proto/hack), or disc/arcade files across a background worker pool,
  saving partial progress continuously and resuming cleanly across restarts.
- **Per-game status and manual identification:** every game displays its identification state
  (`Verified`, `Name Match`, `Manual`, `Identifying`, or `Unidentified`) in details views and Game
  Info. Open **Identify Game...** from a game's context menu or Game Info to search and manually
  link any file to a canonical title, run a single-file **Deep Scan File**, or clear a manual
  match. You can also run **Deep Scan Library** in **Settings -> Library** to hash-verify all
  remaining files on demand, or toggle **Hide Unidentified Games** (off by default) to hide
  unidentified and unsupported ROMs from the library until you turn it back off to inspect or
  manually identify them.
- **Cached in SQLite:** results are stored in `library.sqlite` so each ROM is hashed once, and
  large libraries (10,000+ titles) render from O(1) cached view indices without re-scanning on
  every frame.
- **Automatic version grouping & hardware subsystems:** regional releases, revisions, and
  alternate dumps of the same title are grouped into a single library entry while keeping games on
  different hardware subsystems within multi-system emulators separate (such as Atari 2600 vs 5200
  vs 7800 under `at00emu`, Mega Drive vs Sega CD vs Sega 32X under `mdemu`, PC Engine vs PC Engine
  CD vs SuperGrafx under `pcemu`, Game Boy vs Game Boy Color vs Super Game Boy under `gbemu`,
  Master System vs Game Gear under `msemu`, NES vs Famicom Disk System under `nesemu`, and Neo Geo
  vs Neo Geo CD under `ngemu`). Every view, Game Info overlay, and Versions list displays the exact
  subsystem label and file format badge (`BIN/CUE`, `CHD`, `ZIP`, `A52`, `32X`, `GBC`, `NX`, etc.)
  so you always know what you are running.
- **Sort by System:** switch the sort order (`TITLE A-Z`, `YEAR`, `COMPAT`, or `SYSTEM`) from the
  Start menu, **Settings -> Library**, the FORGE-01 sort chip, or the `SYSTEM` table column header
  in FORGE-01 and FOLIO to group titles by hardware subsystem within multi-system emulators.
- **Scoped visibility (Virtual-User Profiles, Playability & Kids Profiles):** when connected to an
  `emuserver` profile key or child app key, library tabs, launch actions (Co-op / Stream / Library
  Download / Save Sync), and visible game lists filter in O(1) by the profile and key policy's
  allowed systems, platform core playability (hiding systems that have neither a local core on that
  platform nor streaming permission), capability flags (including Co-op, Streaming, Library
  Downloads, Save Sync, Save States, and Kids list editing), and for `kids` profiles the curated
  Kids catalog managed via **Add to Kids**.

## Metadata and artwork providers

emuforge fetches metadata and resized artwork when you ask for it, and caches everything locally in
`library.sqlite` and `pictures/`; browsing only reads that cache. Scrape one title from its actions,
or use **Scan Missing Title Metadata** in **Settings -> Library**, on the per-system folder pages
(**Settings -> Library -> System**), or in **Settings -> Metadata**, where the provider is chosen
too. Setting `online = off` in `settings.txt` sends zero network requests.

| Provider | What is sent | What is cached |
|---|---|---|
| [emuforge hub](https://emuforge.org/hub/api/v1/emulators.json) | Emulator title lists (once per day per active system) | Compatibility stage, screenshots from verified runs, and emulator docs links |
| [REG-Vault](https://regvault.org) | Cartridge MD5 or title name | Synopses, cover art, release year, developer, genres, and player counts |
| [Hasheous](https://hasheous.org) | Cartridge MD5 (for titles not in local lists) | Canonical dump name, region, and year |
| [IGDB](https://www.igdb.com) *(optional personal credentials)* | Title search (default for Switch 2 / `nx2emu`, which is not on REG-Vault and has no standard hash format) | Descriptions, genres, dates, and covers |
| [SteamGridDB API v2](https://www.steamgriddb.com/api/v2) *(optional personal API key)* | Canonical title name | Safe-for-work widescreen Hero banners, transparent title Logos, and 2:3 Grids |
| [Arcade Italia](https://adb.arcadeitalia.net) | An arcade set's name | Descriptions, year, maker, flyers, marquees and other art of arcade games |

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

## Server cache storage

When connected to an `emuserver` instance, downloaded cores, ROMs, and artwork are cached locally
under `server_cache/` (with a 64 GiB allocated-bytes LRU cap for cached games). Optical disc images
(including `.chd`, `.iso`, `.cue`, `.gdi`, `.cdi`, `.m3u`, `.cci`, `.xiso`, and GameCube `.rvz`,
`.wia`, `.gcm`, `.ciso`, and `.gcz`) stream on demand in 256 KiB blocks (coalesced up to 2 MiB
across 4 worker threads into a sparse `.part` file plus `.part.map` bitmap) through `forge-disc`'s
generic `ReadAt` interface so multi-GB images start immediately without a full up-front download;
format-specific container parsing and canonical GameCube identification stay inside `gcemu`. You
can inspect the total size (broken down by ROMs, cores, and artwork) and clear it at any time in
**Settings -> Server** (even when disconnected) or via **Clear Server Cache** in **Settings ->
Library** whenever cached server files exist. Removing a saved server automatically deletes its
cached directory, and orphaned server cache directories are pruned on startup.
