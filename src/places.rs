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

/// **The systems' folders in a folder of games**, with each system's place in [`SYSTEMS`], by what
/// they are called ([`crate::folder_names`]): those in it, in its `roms` (`roms/snes`), and in a
/// maker's (`Nintendo/SNES`). A system can have several.
pub fn discover_in_root(root_dir: &Path) -> Vec<(usize, PathBuf)> {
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
    let mut found = Vec::new();
    look(root_dir, HOLDERS_DEEP, &mut found);
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    found
}

/// **The folders of every system**, by their places in [`SYSTEMS`]: the app's own folder of each,
/// then auto-discovered console subfolders inside `settings.rom_roots`, then explicit per-system
/// overrides in `settings.folders`. A system that this build does not have is left out.
pub fn folders(settings: &Settings, data: &Path) -> Vec<(usize, PathBuf)> {
    let mut all: Vec<(usize, PathBuf)> =
        (0..SYSTEMS.len()).map(|at| (at, own_folder(data, at))).collect();
    for rom_root in &settings.rom_roots {
        let Some(root_path) = root(rom_root) else { continue };
        for pair in discover_in_root(&root_path) {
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
    const TOP: &str = "/picked";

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
}
