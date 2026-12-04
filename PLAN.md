# The front end: the plan

The front end is the app that joins every emuforge core. It finds a player's games, knows what
each one is, shows them well, and starts each in its core. It comes to every platform: Linux,
Windows, macOS, Android and later more. It is held to the same standard as a core: **lean, from
the start of the app to the screen**, and measured in use.

The first version (`README.md`, `NOTES.md`) proved that every core runs from one app. This plan
is for the real one. The owner decided what is marked **decided**; the rest is a proposal.

## What a player can expect

- **Point it at a folder, and the games are there,** with their right names, each known by its
  data and not by its file name. Nothing has to be set up first.
- **It works offline,** always and fully. What it got from the network is kept.
- A gamepad, touch, a keyboard and a mouse all work, everywhere.
- **Views:** a list with details, tiles, and a wheel where there is the art for it.
- Favourites, recently played, collections, search, and filters (system, genre, players, year,
  how far a game gets in our core).
- Picking up where the player left off, with the savestates' pictures.
- **emuforge's own word on each game:** how far it gets in our core, from the compatibility
  database, and the emulator's docs.
- Later: themes, video, a screen saver of games, achievements and manuals.

## Cores: linked first (decided)

The front end talks to cores through one trait, `CoreHost`, with two sides:

- **Linked:** every core compiled into the app. Android does this now, and the desktop does
  the same at first. The build is then GPL-3.0-only, as it is on Android (decided: fine).
- **Loaded:** each emulator's one binary, loaded through the C API, where a platform allows it.
  It comes when the C API and the test core exist ([cores and front
  ends](https://github.com/emuforge/harness/blob/main/guides/frontends.md)). The front end is the
  first real user of both, so its needs shape them.
- **libretro cores** from the player's own folder, on the desktop only (decided: the owner wants
  both ways): a second choice for a system of ours, or a system of its own, through forge's host.
  Built: `NOTES.md` ("libretro, both ways"). Cores that draw with the GPU come later.

The rest of the front end does not know which side runs a game.

## Knowing what a game is

Identity and metadata are two different things, and each has its own providers. **A game's
identity never depends on the network.**

### Cartridges: their hashes

The front end reads each cartridge once, and works out every hash that a provider may ask for:

| Hash | Of what | For |
|---|---|---|
| SHA-1 | the ROM's data without a header that a dumper added | **our own id**, as each lab's `games.tsv` has it |
| MD5, CRC32, SHA-1, SHA-256 | the whole file | other catalogs, which key whole files |
| MD5, CRC32 | the data without its header | other catalogs, which key that |

### Discs: what is on them

**A hash of a disc image is not a good way to know it.** The same disc is a CUE with its BIN
files, a CHD, an ISO or a ZIP, dumped with other offsets or with its tracks split another way, and
each gives another hash. It is also slow: a whole image has to be read. So **a disc is known by
what is written on it,** which the core reads as it would to play it:

- **The Xbox:** the boot executable's certificate (xbemu's `disc_info`): the title's name, id,
  version and regions, and when it was built. The id is our own id, as xbemu's database has it.
- **The Mega CD:** its header in the first sectors: the titles, the product code, and the
  regions. Our own id is the SHA-1 of where its tracks are and of its first 16 sectors (mdemu's
  lab), which is the same for every kind of image.
- Each new disc console says what it has: a boot file's name, a serial, a title.

Only the start of a disc is read, so a large collection is listed in seconds. Outside catalogs
mostly key a disc by its hashes, so **a disc is matched to them by its serial where they have
one, and otherwise by its name**: the name on the disc and the file's name, made plain (no
region, revision or disc number, no punctuation, and "The" in its place), within its system.
Such a match is less sure, and is kept with how it was made.

### What the core says

**The core says how its files are read,** by the same `identify` that its lab has
(`forge-sweep`), so the front end and the lab cannot disagree. It also gives what it read of the
game: a name, a serial or product code, regions, a version and a disc's number, where the game
has them. That is a call of the core interface, made without starting the game.

**What was worked out is kept,** by path, size and time of change, so looking at a folder again
takes no reading. A new file is listed, and can be played, before it is known.

### Identity providers

They turn hashes into "this dump, of this game".

| Provider | What it has | Offline |
|---|---|---|
| **Each emulator's `games.tsv`** | our ids, releases, names and publishers: what the lab runs | yes: it comes with the app |
| **Hasheous** (`hasheous.org`) | No-Intro, Redump, TOSEC and MAME: every dump's hashes and names | no; what it said is kept |

### Metadata providers (decided: a standard)

They turn an identity into what is shown: names in each language, region, year, developer,
publisher, genres, players, a description, and pictures by kind (box front and back,
screenshots, logo or wheel, fan art, video, bezel).

| Provider | What it has | Offline |
|---|---|---|
| **The hub** | how far a game gets in our core, its pictures from our runs, and a link to the emulator's docs | what it said is kept |
| **regvault** (`regvault.org`), the default (decided) | descriptions, box art, screenshots, logos | what it said is kept |
| **The player** | anything they change | yes |
| Later: files that other apps wrote, ScreenScraper, IGDB | | |

A provider is a Rust crate that implements one trait. It gets what is known of a game (system,
hashes, our id, names) and gives back a record in **one format for all**, with each field's
source, how sure it is, and the credit and licence that its source asks for. A second network
provider is added early, so that the format is proven to be general.

### How they are joined

The catalogs do not match one to one: each picks its own dumps, and the same hash can have two
names in two of them. So the front end keeps **its own table of matches**, and for each match
how it was made, in this order:

1. one of the game's hashes is the provider's key (cartridges);
2. another release of the same game is, by the provider's own list of variants;
3. an id or serial that both sides have (such as IGDB's, or a disc's product code);
4. the name, the system and the region, which is the least sure, and the usual way for discs.

What the player chose wins, and is never overwritten. Where two sources disagree, the surer one
is shown, and both are kept.

### regvault's limits

Its terms allow personal use without an account. They forbid mirroring the catalog, and the
public API answers 1,000 requests a day for each address. So:

- **The front end asks for a game only when it is about to be seen,** and keeps the answer
  for good. A large library fills in over days, in the background, without the player waiting.
- It backs off when it is told to, and nothing is ever shown as missing because of it.
- Nothing of regvault's goes into this repository, the app's files, CI or the site.
- Descriptions name "REG-Vault", with a link, as its terms ask.

## The hub and the docs (decided: tight, and offline without nags)

The hub and the emulators' docs are part of the app, not links out of it:

- each game shows how far it gets in our core, and when that was last measured;
- a game with no art of its own gets the pictures of our own runs;
- each system links to its emulator's overview and status, which the app can show itself.

**Offline, nothing is missing.** The app shows what it last got, and says nothing about the
network. **Nothing is greyed out, and there are no messages or banners about being offline.**
What it has never had is simply not shown. When the network comes back, it catches up without a
word.

## Views (open)

- **A list with details** and **tiles** come first. Both look right with no art at all: a game
  without any shows its name, system and year, set in a card of the theme's.
- **The wheel** needs a picture for almost every game, so it is offered for a system only where
  its games have the art for it.
- The app opens in the view that fits the screen, and remembers the player's choice.

Which view is the default is still open.

## Lean

- **No web view and no toolkit.** The views are drawn with what forge-app already has (its
  window and GL), in the menu's look.
- **When nothing moves, nothing runs:** a frame is drawn only after a change, and an
  animation runs only while it moves. Video is off on battery.
- **While a game runs, the front end sleeps.** The core has the screen.
- Pictures are made small once, when they arrive, so a page of tiles never decodes a large
  image. They are decoded away from the main thread, and only as many as fit in a set amount of
  memory are kept.
- The library is one SQLite file. The aim is that it opens at once with ten thousand games in
  it; it is measured before it is claimed.
- **Measured** as a core is, in use: the CPU of every thread and the wakeups while a view is
  still, the memory with 10,000 games, the time to the first picture, and the time from picking
  a game to its first frame.
- What comes from a provider is data. Descriptions are plain text. Pictures are read by Rust
  decoders, within limits of size.

## The order

Where it is: steps 1 and 2 are built, on Linux and Android, except what `NOTES.md` lists as open.
Step 2's providers are in `src/meta`, and what building them found is in `NOTES.md`.

1. **The library:** finding games, hashes, what discs say, the identity of each from `games.tsv`, the SQLite file,
   and the list view, on Linux and Android from one code base.
2. **Providers:** the provider trait, the hub, regvault and Hasheous, the table of matches, and
   pictures made small; tiles.
3. **Playing:** favourites, recently played, collections, filters, picking up where a game was
   left, and the docs in the app. (One entry for each game with its versions, and search, came
   early, with step 1.)
4. **More:** the wheel, themes, video, a second network provider, loaded cores on the desktop,
   Windows and macOS.

### Hasheous's terms

It is free and open (its code is AGPL-3.0), and other projects that manage games use it. Its
terms ask that its limits are kept and never got around, and that metadata it passes on from
others (IGDB, ScreenScraper) is credited to its source with a link. So the front end asks it
once for each cartridge that emuforge's lists do not know, keeps the answer, and backs off when
it is told to, as with regvault. It keeps only Hasheous's own signatures and the other catalogs'
ids, and passes on no metadata of theirs.

Its metadata proxy gives IGDB's and ScreenScraper's data through one key for the app, instead of
an account of each player's own. That would make either of them the second network provider
with little work. An app's key is had from its team.

## Open questions

- Each step's measurements, with their limits, go in `NOTES.md` as it is done.
