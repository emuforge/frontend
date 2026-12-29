//! **Where games are**, as the library lists them: folders by their paths, and on Android also
//! folders that its folder picker gave, which the app reads only through the picker's grant
//! (forge-app's `standalone::documents`). Such a folder has a path of its own here
//! ([`root`]), under which forge opens its files the picker's way
//! (`forge_disc::opened::provide_folder`), so the library, the identification of games and the
//! cores read it as any other folder.

use std::path::{Path, PathBuf};

use crate::SYSTEMS;
pub use crate::folder_names::system_of as match_system_folder;
use crate::folder_names::{holds_systems, system_of};
use crate::settings::{Place, Settings};

/// A file or a folder in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Its path.
    pub path: PathBuf,
    /// Whether it is a folder.
    pub folder: bool,
    /// Its size, in bytes.
    pub size: u64,
    /// When it last changed, in seconds since 1970.
    pub modified: i64,
}

/// **What is in a folder**, without hidden files. A link to a folder is a folder.
pub fn list(folder: &Path) -> Vec<Item> {
    #[cfg(target_os = "android")]
    if let Some(items) = android::list(folder) {
        return items;
    }
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    entries
        .flatten()
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|entry| {
            let path = entry.path();
            let meta = std::fs::metadata(&path).ok()?;
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            Some(Item { path, folder: meta.is_dir(), size: meta.len(), modified })
        })
        .collect()
}

/// Like [`list`], but skips `stat()` calls for directories and regular files whose extension
/// cannot match `kinds`, `.cue`, `.m3u`, or `noload.txt`.
pub fn list_for_games(folder: &Path, kinds: &[&str]) -> Vec<Item> {
    #[cfg(target_os = "android")]
    if let Some(items) = android::list(folder) {
        return items;
    }
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let matches_game_file = |path: &Path| -> bool {
        let Some(ext) = path.extension() else { return false };
        ext.eq_ignore_ascii_case("cue")
            || ext.eq_ignore_ascii_case("m3u")
            || kinds.iter().any(|k| ext.eq_ignore_ascii_case(k))
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let name_lossy = name.to_string_lossy();
            if name_lossy.starts_with('.') {
                return None;
            }
            let is_noload = name_lossy.eq_ignore_ascii_case("noload.txt");
            drop(name_lossy);
            let path = entry.path();
            if let Ok(ft) = entry.file_type() {
                if ft.is_dir() {
                    return Some(Item { path, folder: true, size: 0, modified: 0 });
                }
                if ft.is_file() {
                    if is_noload {
                        return Some(Item { path, folder: false, size: 0, modified: 0 });
                    }
                    if !matches_game_file(&path) {
                        return None;
                    }
                    let meta = entry.metadata().ok()?;
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_secs() as i64);
                    return Some(Item { path, folder: false, size: meta.len(), modified });
                }
            }
            // Symlink or filesystem without d_type: fall back to metadata().
            let meta = std::fs::metadata(&path).ok()?;
            let is_dir = meta.is_dir();
            if !is_dir && !is_noload && !matches_game_file(&path) {
                return None;
            }
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            Some(Item { path, folder: is_dir, size: meta.len(), modified })
        })
        .collect()
}

/// **The path that the library knows a place by:** a folder's own, or the one that a picked
/// folder has here. `None` for a picked folder where there is no picker (on the desktop).
pub fn root(place: &Place) -> Option<PathBuf> {
    match place {
        Place::Path(path) => Some(path.clone()),
        #[cfg(target_os = "android")]
        Place::Tree(tree) => Some(android::root(tree)),
        #[cfg(target_os = "ios")]
        Place::Tree(tree) => Some(PathBuf::from(tree)),
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        Place::Tree(_) => None,
    }
}

/// **A place, as the player reads it:** a folder's path, or the name that the system shows for a
/// picked one.
pub fn name(place: &Place) -> String {
    match place {
        Place::Path(path) => path.display().to_string(),
        #[cfg(target_os = "android")]
        Place::Tree(tree) => android::name(tree),
        #[cfg(not(target_os = "android"))]
        Place::Tree(tree) => tree.clone(),
    }
}

/// The app's own folder of a system's games, in its data folder, which is always looked in.
pub fn own_folder(data: &Path, system: usize) -> PathBuf {
    data.join("games").join(SYSTEMS[system].folder)
}

/// How deep in a root the systems' folders are: in itself, in its `roms`, or in a maker's there.
const HOLDERS_DEEP: usize = 2;

/// Extensions that can belong to multiple systems or archives and therefore cannot uniquely
/// identify a console on their own.
const AMBIGUOUS_EXTS: [&str; 9] = ["zip", "7z", "bin", "iso", "cue", "chd", "m3u", "rom", "img"];

/// Maps every file extension that belongs to **exactly one** system in [`SYSTEMS`] (excluding
/// generic archive/disc containers) to its system index.
fn unique_extension_map() -> &'static std::collections::HashMap<String, usize> {
    static MAP: std::sync::OnceLock<std::collections::HashMap<String, usize>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| {
        let mut counts: std::collections::HashMap<String, Option<usize>> =
            std::collections::HashMap::new();
        for (idx, sys) in SYSTEMS.iter().enumerate() {
            for ext in sys.kinds() {
                let lower = ext.to_ascii_lowercase();
                if AMBIGUOUS_EXTS.contains(&lower.as_str()) {
                    continue;
                }
                counts
                    .entry(lower)
                    .and_modify(|slot| {
                        if *slot != Some(idx) {
                            *slot = None;
                        }
                    })
                    .or_insert(Some(idx));
            }
        }
        counts.into_iter().filter_map(|(ext, sys)| sys.map(|s| (ext, s))).collect()
    })
}

/// Fast, zero-extraction sanity check: returns `true` if `folder` (or one level of non-BIOS
/// subfolders) contains at least one file matching `kinds`.
fn folder_has_any_kind(folder: &Path, kinds: &[&str]) -> bool {
    let mut checked = 0usize;
    let mut subdirs = Vec::new();
    for item in list_for_games(folder, kinds) {
        if !item.folder {
            let name = item.path.file_name().unwrap_or_default().to_string_lossy();
            if !name.eq_ignore_ascii_case("noload.txt") {
                return true;
            }
        } else if subdirs.len() < 16 {
            let name = item.path.file_name().unwrap_or_default().to_string_lossy();
            if !crate::folder_names::is_for_bios(&name) {
                subdirs.push(item.path);
            }
        }
        checked += 1;
        if checked >= 128 {
            break;
        }
    }
    for sub in subdirs {
        for item in list_for_games(&sub, kinds) {
            if !item.folder {
                let name = item.path.file_name().unwrap_or_default().to_string_lossy();
                if !name.eq_ignore_ascii_case("noload.txt") {
                    return true;
                }
            }
        }
    }
    false
}

/// Infers a console purely from unambiguous file extensions inside `folder` (and one level of
/// subfolders), without opening or extracting any archives.
///
/// Returns `Some(system)` only when at least one unambiguous ROM file is present and at least 90%
/// of unambiguous files belong to that single system.
#[must_use]
pub fn infer_system_from_extensions(folder: &Path) -> Option<usize> {
    fn tally(
        dir: &Path,
        map: &std::collections::HashMap<String, usize>,
        counts: &mut std::collections::HashMap<usize, usize>,
        total: &mut usize,
        sampled: &mut usize,
        subdirs: Option<&mut Vec<PathBuf>>,
    ) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut subdirs = subdirs;
        for entry in rd.flatten() {
            if *sampled >= 128 {
                break;
            }
            let name = entry.file_name();
            let lossy = name.to_string_lossy();
            if lossy.starts_with('.') {
                continue;
            }
            let path = entry.path();
            if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                if let Some(subs) = subdirs.as_deref_mut()
                    && subs.len() < 12
                    && !crate::folder_names::is_for_bios(&lossy)
                {
                    subs.push(path);
                }
                continue;
            }
            *sampled += 1;
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                let lower = ext.to_ascii_lowercase();
                if let Some(&sys) = map.get(&lower) {
                    *counts.entry(sys).or_default() += 1;
                    *total += 1;
                }
            }
        }
    }

    let map = unique_extension_map();
    let mut counts: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    let mut total = 0usize;
    let mut sampled = 0usize;
    let mut subdirs = Vec::new();

    tally(folder, map, &mut counts, &mut total, &mut sampled, Some(&mut subdirs));
    if total == 0 {
        for sub in subdirs {
            tally(&sub, map, &mut counts, &mut total, &mut sampled, None);
            if sampled >= 128 {
                break;
            }
        }
    }
    if total == 0 {
        return None;
    }
    let (&best_sys, &best_cnt) = counts.iter().max_by_key(|(_, c)| *c)?;
    (best_cnt * 10 >= total * 9).then_some(best_sys)
}

/// **The systems' folders in a folder of games**, with each system's place in [`SYSTEMS`], by what
/// they are called ([`crate::folder_names`]):
///
/// 1. Direct system folder: if `root_dir` itself (or `display_name`) names a console (for example
///    `/home/james/cdgames/psx` or `/home/james/roms/nes`), maps `root_dir` directly to it.
/// 2. Multi-console root: scans subfolders inside `root_dir`, its `roms/`, and maker folders
///    (`Nintendo/SNES`).
/// 3. Ancestor folder: if `root_dir` is a subfolder inside a console folder (for example
///    `/home/james/cdgames/psx/RPGs`) and contains matching files, inherits that console.
/// 4. Unambiguous extension fallback: if files directly inside `root_dir` have extensions unique
///    to a single console (for example `.sfc` or `.z64`), infers that console without extracting
///    any archives.
pub fn discover_in_root_named(
    root_dir: &Path,
    display_name: Option<&str>,
) -> Vec<(usize, PathBuf)> {
    fn look(folder: &Path, deep: usize, found: &mut Vec<(usize, PathBuf)>) {
        for item in list(folder).into_iter().filter(|item| item.folder) {
            let Some(name) = item.path.file_name().and_then(|n| n.to_str()) else { continue };
            if let Some(system) = system_of(name).and_then(crate::system) {
                found.push((system, item.path));
            } else if deep > 0 && holds_systems(name) {
                look(&item.path, deep - 1, found);
            }
        }
    }

    // 1. Direct console folder (e.g. `/home/james/cdgames/psx` or `/home/james/roms/nes`).
    let own_name = display_name
        .and_then(|n| Path::new(n).file_name().and_then(|s| s.to_str()).or(Some(n)))
        .or_else(|| root_dir.file_name().and_then(|n| n.to_str()));
    if let Some(name) = own_name
        && let Some(system) = system_of(name).and_then(crate::system)
    {
        return vec![(system, root_dir.to_path_buf())];
    }

    // 2. Standard multi-console root scan.
    let mut found = Vec::new();
    look(root_dir, HOLDERS_DEEP, &mut found);
    if !found.is_empty() {
        found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        return found;
    }

    // 3. Subfolder inside a console folder (e.g. `/home/james/cdgames/psx/RPGs`), sanity-checked
    //    to confirm it actually holds files of that console's extensions.
    let mut cur = root_dir.parent();
    for _ in 0..2 {
        let Some(anc) = cur else { break };
        if let Some(name) = anc.file_name().and_then(|n| n.to_str())
            && let Some(system) = system_of(name).and_then(crate::system)
        {
            if folder_has_any_kind(root_dir, &SYSTEMS[system].kinds()) {
                return vec![(system, root_dir.to_path_buf())];
            }
            break;
        }
        cur = anc.parent();
    }

    // 4. Custom-named folder containing unambiguous single-console ROM extensions (no extraction).
    if let Some(system) = infer_system_from_extensions(root_dir) {
        return vec![(system, root_dir.to_path_buf())];
    }

    found
}

/// Convenience wrapper around [`discover_in_root_named`] using `root_dir`'s path name.
pub fn discover_in_root(root_dir: &Path) -> Vec<(usize, PathBuf)> {
    discover_in_root_named(root_dir, None)
}

/// When `folder` is a direct single-system folder (such as `/home/james/roms/nes`), checks whether
/// its parent directory contains other sibling console folders (such as `snes`, `md`, `psx`).
///
/// Returns `Some((parent_dir, sibling_system_indices))` when at least one sibling console exists.
#[must_use]
pub fn sibling_systems_in_parent(folder: &Path) -> Option<(PathBuf, Vec<usize>)> {
    let discovered = discover_in_root(folder);
    if discovered.len() != 1 || discovered[0].1 != folder {
        return None;
    }
    let own_sys = discovered[0].0;
    let parent = folder.parent()?;
    // Never suggest filesystem roots (e.g. `/` or `C:\`).
    parent.parent()?;
    let mut siblings: Vec<usize> = list(parent)
        .into_iter()
        .filter(|item| item.folder && item.path != folder)
        .filter_map(|item| {
            let name = item.path.file_name()?.to_str()?;
            system_of(name).and_then(crate::system)
        })
        .filter(|&sys| sys != own_sys)
        .collect();
    siblings.sort_unstable();
    siblings.dedup();
    (!siblings.is_empty()).then(|| (parent.to_path_buf(), siblings))
}

/// **The folders of every system**, by their places in [`SYSTEMS`]: the app's own folder of each,
/// then auto-discovered console subfolders inside `settings.rom_roots`, then explicit per-system
/// overrides in `settings.folders`. A system that this build does not have is left out.
pub fn folders(settings: &Settings, data: &Path) -> Vec<(usize, PathBuf)> {
    let mut all: Vec<(usize, PathBuf)> =
        (0..SYSTEMS.len()).map(|at| (at, own_folder(data, at))).collect();
    for rom_root in &settings.rom_roots {
        let Some(root_path) = root(rom_root) else { continue };
        let display = name(rom_root);
        for pair in discover_in_root_named(&root_path, Some(&display)) {
            if !all.contains(&pair) {
                all.push(pair);
            }
        }
    }
    for folder in &settings.folders {
        let (Some(at), Some(root)) = (crate::system(&folder.system), root(&folder.place)) else {
            continue;
        };
        if !all.contains(&(at, root.clone())) {
            all.push((at, root));
        }
    }
    all
}

/// Gives a picked folder's grant back, once no system has it any more.
pub fn forget(place: &Place, settings: &Settings) {
    #[cfg(target_os = "android")]
    if let Place::Tree(tree) = place
        && !settings.folders.iter().any(|f| &f.place == place)
        && !settings.rom_roots.iter().any(|r| r == place)
    {
        android::forget(tree);
    }
    #[cfg(not(target_os = "android"))]
    let _ = (place, settings);
}

/// Virtual path prefix used on Android for folders granted by the document tree picker.
#[cfg(target_os = "android")]
pub const ANDROID_PREFIX: &str = android::TOP;

#[cfg(target_os = "android")]
mod android {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, PoisonError};

    use forge_app::standalone::documents;

    use super::Item;

    /// A folder that the picker gave, with the ids of what was found in it.
    struct Tree {
        tree: String,
        root: PathBuf,
        name: String,
        /// Each file's and folder's id, by its path in the tree.
        ids: Mutex<HashMap<PathBuf, String>>,
    }

    static TREES: Mutex<Vec<Arc<Tree>>> = Mutex::new(Vec::new());

    /// Where picked folders are, here: nothing is at these paths but what forge opens their way.
    pub(super) const TOP: &str = "/picked";

    fn find(path: &Path) -> Option<(Arc<Tree>, PathBuf)> {
        let trees = TREES.lock().unwrap_or_else(PoisonError::into_inner);
        trees.iter().find_map(|tree| {
            let inside = path.strip_prefix(&tree.root).ok()?;
            Some((Arc::clone(tree), inside.to_owned()))
        })
    }

    /// A tree's path here: the same each time, from its address.
    pub(super) fn root(tree: &str) -> PathBuf {
        if let Some(known) =
            TREES.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|t| t.tree == tree)
        {
            return known.root.clone();
        }
        // Its address, with what a path cannot have made plain, and a hash of all of it.
        let hash = tree.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        let tail: String = tree
            .rsplit('/')
            .next()
            .unwrap_or("")
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let root = Path::new(TOP).join(format!("{hash:016x}-{tail}"));
        let known = Arc::new(Tree {
            tree: tree.to_owned(),
            root: root.clone(),
            name: documents::name(tree).unwrap_or_else(|| tree.to_owned()),
            ids: Mutex::new(HashMap::new()),
        });
        let opener = Arc::clone(&known);
        forge_disc::opened::provide_folder(
            &root,
            Arc::new(move |inside: &Path| {
                let id = id_of(&opener, inside)
                    .ok_or_else(|| std::io::Error::other("it is not in the picked folder"))?;
                documents::open(&opener.tree, &id)
            }),
        );
        TREES.lock().unwrap_or_else(PoisonError::into_inner).push(known);
        root
    }

    /// The name that the system shows for a tree.
    pub(super) fn name(tree: &str) -> String {
        let root = root(tree);
        find(&root).map_or_else(|| tree.to_owned(), |(known, _)| known.name.clone())
    }

    /// A file's or folder's id, by its path in the tree: as it was found, or else looked for
    /// from the top. The top has none.
    fn id_of(tree: &Tree, inside: &Path) -> Option<String> {
        if let Some(id) = tree.ids.lock().unwrap_or_else(PoisonError::into_inner).get(inside) {
            return Some(id.clone());
        }
        let name = inside.file_name()?.to_string_lossy().into_owned();
        let parent = inside.parent().filter(|p| !p.as_os_str().is_empty());
        let parent_id = match parent {
            Some(parent) => Some(id_of(tree, parent)?),
            None => None,
        };
        let found = documents::list(&tree.tree, parent_id.as_deref()).ok()?;
        let mut ids = tree.ids.lock().unwrap_or_else(PoisonError::into_inner);
        for document in &found {
            ids.insert(parent.unwrap_or(Path::new("")).join(&document.name), document.id.clone());
        }
        found.into_iter().find(|d| d.name == name).map(|d| d.id)
    }

    /// What is in a folder of a picked tree, or `None` for a folder that is not in one.
    pub(super) fn list(folder: &Path) -> Option<Vec<Item>> {
        let (tree, inside) = find(folder)?;
        let id = if inside.as_os_str().is_empty() { None } else { id_of(&tree, &inside) };
        if !inside.as_os_str().is_empty() && id.is_none() {
            return Some(Vec::new());
        }
        let found = match documents::list(&tree.tree, id.as_deref()) {
            Ok(found) => found,
            Err(e) => {
                log::warn!(target: "library", "{}: {e}", tree.name);
                return Some(Vec::new());
            }
        };
        let mut ids = tree.ids.lock().unwrap_or_else(PoisonError::into_inner);
        let items = found
            .into_iter()
            .filter(|d| !d.name.starts_with('.'))
            .map(|d| {
                ids.insert(inside.join(&d.name), d.id.clone());
                Item {
                    path: folder.join(&d.name),
                    folder: d.folder,
                    size: d.size,
                    modified: d.modified / 1000,
                }
            })
            .collect();
        Some(items)
    }

    /// Gives a tree's grant back, and forge opens nothing its way any more.
    pub(super) fn forget(tree: &str) {
        let mut trees = TREES.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = trees.iter().position(|t| t.tree == tree) {
            forge_disc::opened::withdraw_folder(&trees[at].root);
            trees.remove(at);
        }
        documents::release(tree);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_lists_its_files_and_folders_with_their_sizes() {
        let home = tempfile::tempdir().expect("a folder");
        std::fs::create_dir(home.path().join("disc")).expect("a folder");
        std::fs::write(home.path().join("game.nes"), b"1234").expect("a file");
        std::fs::write(home.path().join(".hidden"), b"").expect("a file");
        let mut items = list(home.path());
        items.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(items.len(), 2);
        assert!(items[0].folder);
        assert_eq!((items[1].folder, items[1].size), (false, 4));
        assert!(items[1].modified > 0);
    }

    #[test]
    fn every_system_has_its_own_folder_and_the_settings_add_theirs() {
        let mut settings = Settings::default();
        settings.add_folder("md", Place::Path("/games/md".into()));
        settings.add_folder("nothing", Place::Path("/games/x".into()));
        let all = folders(&settings, Path::new("/data"));
        assert_eq!(all.len(), SYSTEMS.len() + 1);
        assert_eq!(all[0], (0, PathBuf::from("/data/games/nes")));
        assert_eq!(all.last(), Some(&(crate::system("md").expect("md"), "/games/md".into())));
    }

    #[test]
    fn root_rom_folders_discover_esde_aliases_and_nointro_names() {
        let root_dir = tempfile::tempdir().expect("tempdir");
        for name in [
            "nes",
            "Nintendo - Super Nintendo Entertainment System",
            "Sega - Mega Drive - Genesis",
            "Sega - 32X",
            "Nintendo - Nintendo 64 (BigEndian)",
            "mastersystem",
            "Sega - Game Gear",
            "sg-1000",
            "xbox",
            "bios_dumps",
        ] {
            std::fs::create_dir(root_dir.path().join(name)).expect("dir");
        }
        let found = discover_in_root(root_dir.path());
        assert_eq!(found.len(), 9, "bios_dumps ignored; all 9 console dirs discovered");
    }

    #[test]
    fn the_layouts_of_other_front_ends_are_found() {
        let at = tempfile::tempdir().expect("a folder");
        for folder in [
            "roms/genesis",
            "roms/segacd/Sonic CD (USA)",
            "roms/Nintendo/Game Boy",
            "bios/psx",
            "snes/roms",
            "snes/bios",
            "holiday/nes",
        ] {
            std::fs::create_dir_all(at.path().join(folder)).expect("folders");
        }
        let found: Vec<(&str, String)> = discover_in_root(at.path())
            .into_iter()
            .map(|(system, path)| {
                let path = path.strip_prefix(at.path()).expect("in it");
                (SYSTEMS[system].folder, path.to_string_lossy().into_owned())
            })
            .collect();
        let of = |system, path: &str| (system, path.to_owned());
        assert_eq!(
            found,
            [
                of("snes", "snes"),
                of("md", "roms/genesis"),
                of("md", "roms/segacd"),
                of("gb", "roms/Nintendo/Game Boy"),
            ]
        );
    }

    #[test]
    fn direct_system_folders_ancestors_and_extensions_are_detected() {
        let base = tempfile::tempdir().expect("tempdir");

        // 1. Direct console folders (`/home/james/cdgames/psx` and `/home/james/roms/nes`).
        let psx_dir = base.path().join("cdgames").join("psx");
        let nes_dir = base.path().join("roms").join("nes");
        let snes_dir = base.path().join("roms").join("snes");
        std::fs::create_dir_all(&psx_dir).unwrap();
        std::fs::create_dir_all(&nes_dir).unwrap();
        std::fs::create_dir_all(&snes_dir).unwrap();

        let psx_found = discover_in_root(&psx_dir);
        assert_eq!(psx_found.len(), 1);
        assert_eq!(SYSTEMS[psx_found[0].0].folder, "psx");
        assert_eq!(psx_found[0].1, psx_dir);

        let nes_found = discover_in_root(&nes_dir);
        assert_eq!(nes_found.len(), 1);
        assert_eq!(SYSTEMS[nes_found[0].0].folder, "nes");
        assert_eq!(nes_found[0].1, nes_dir);

        // Parent sibling detection sees `snes` beside `nes` in `roms/`, and nothing beside `psx`.
        let (parent, siblings) =
            sibling_systems_in_parent(&nes_dir).expect("snes sibling in roms/");
        assert_eq!(parent, base.path().join("roms"));
        assert!(siblings.iter().any(|&s| SYSTEMS[s].folder == "snes"));
        assert!(sibling_systems_in_parent(&psx_dir).is_none());

        // 2. Subfolder inside a console folder (`/home/james/cdgames/psx/RPGs`) with matching files.
        let rpg_dir = psx_dir.join("RPGs");
        std::fs::create_dir_all(&rpg_dir).unwrap();
        std::fs::write(rpg_dir.join("Disc 1.chd"), b"chd").unwrap();
        let rpg_found = discover_in_root(&rpg_dir);
        assert_eq!(rpg_found.len(), 1);
        assert_eq!(SYSTEMS[rpg_found[0].0].folder, "psx");
        assert_eq!(rpg_found[0].1, rpg_dir);

        // 3. Custom-named folder inferred from unambiguous extensions (no ZIP extraction).
        let custom_dir = base.path().join("favorites_collection");
        std::fs::create_dir_all(&custom_dir).unwrap();
        std::fs::write(custom_dir.join("Super Metroid.sfc"), b"rom").unwrap();
        std::fs::write(custom_dir.join("Chrono Trigger.smc"), b"rom").unwrap();
        let ext_found = discover_in_root(&custom_dir);
        assert_eq!(ext_found.len(), 1);
        assert_eq!(SYSTEMS[ext_found[0].0].folder, "snes");
        assert_eq!(ext_found[0].1, custom_dir);

        // 4. Custom-named folder with only ambiguous `.zip` files returns empty rather than guessing.
        let ambig_dir = base.path().join("mystery_zips");
        std::fs::create_dir_all(&ambig_dir).unwrap();
        std::fs::write(ambig_dir.join("something.zip"), b"PK").unwrap();
        assert!(discover_in_root(&ambig_dir).is_empty());
    }
}
