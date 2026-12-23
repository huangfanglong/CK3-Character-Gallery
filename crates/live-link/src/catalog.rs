//! The gene files that a running CK3 uses: those of the installation, changed by the enabled mods.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::{Result, dna_error};
use crate::genes::{GeneCatalog, Node, parse_script};
use crate::process::check_running;
use crate::windows::documents_folder;

const MAX_CONFIGURATION: usize = 2_000_000;
const MAX_CATALOG: usize = 64_000_000;
const MAX_MODS: usize = 2000;
const GENE_FOLDER: &str = r"common\genes";

/// Where CK3 can keep the user's settings and mods.
pub(crate) fn user_data_folders() -> Vec<PathBuf> {
    let game = |documents: PathBuf| documents.join(r"Paradox Interactive\Crusader Kings III");
    let in_profile = |profile: PathBuf| game(profile.join("Documents"));
    let from_variable = |name| env::var_os(name).filter(|value| !value.is_empty());
    let candidates = [
        from_variable("CK3_USER_DATA_DIRECTORY").map(PathBuf::from),
        documents_folder().map(game),
        env::home_dir().map(in_profile),
        from_variable("OneDrive").map(PathBuf::from).map(in_profile),
        from_variable("OneDriveCommercial")
            .map(PathBuf::from)
            .map(in_profile),
    ];
    let mut folders: Vec<PathBuf> = Vec::new();
    for folder in candidates.into_iter().flatten() {
        if !folders
            .iter()
            .any(|known| lower_case(known) == lower_case(&folder))
        {
            folders.push(folder);
        }
    }
    folders
}

/// Reads the genes that the game with this executable uses. Any doubt about the enabled mods is an
/// error, because the values of a character only have a meaning with exactly the right genes.
pub(crate) fn load(
    executable: &Path,
    user_data: &[PathBuf],
    stop: &AtomicBool,
) -> Result<GeneCatalog> {
    let base = find_base_folder(executable)?;
    let mut hash = Sha256::new();
    let mut remember = |parts: [&str; 3]| {
        for part in parts {
            hash.update(part);
            hash.update([0u8]);
        }
    };
    let mut files = BTreeMap::new();
    add_gene_files(&mut files, &base, "base-game")?;
    if files.is_empty() {
        return Err(dna_error("CK3’s base-game gene files are empty.").into());
    }
    if let Some(mods) = read_enabled_mods(user_data)? {
        remember(["enabled mods", "", &mods.configuration]);
        let allowed = known_mod_folders(&base, &mods.user_data);
        for entry in &mods.entries {
            check_running(stop)?;
            let path = descriptor_path(&mods.user_data, entry)?;
            let name = file_name(&path);
            let text = read_if_present(&path)?.ok_or_else(|| {
                dna_error(format_args!("the enabled mod descriptor “{name}” was not found. Live DNA will not guess the active gene catalog."))
            })?;
            let descriptor = Descriptor::parse(&text, &name)?;
            let folder = descriptor.folder(&mods.user_data, &allowed)?;
            remember(["mod", entry, &text]);
            if descriptor.replaces_genes {
                files.clear();
            }
            add_gene_files(&mut files, &folder.join(GENE_FOLDER), entry)?;
        }
    }
    if files.is_empty() {
        return Err(dna_error("the enabled mods removed every raw-DNA gene definition.").into());
    }
    let mut size = 0;
    let mut texts = Vec::new();
    for (name, file) in files {
        check_running(stop)?;
        let text = read_if_present(&file.path)?
            .ok_or_else(|| unreadable(&file.path, &io::ErrorKind::NotFound.into()))?;
        size += text.len();
        if size > MAX_CATALOG {
            let problem = "the effective installation gene catalog is too large.";
            return Err(dna_error(problem).into());
        }
        remember([&file.origin, &name, &text]);
        texts.push((name, text));
    }
    Ok(GeneCatalog::parse(
        &texts,
        format!("{:x}", hash.finalize()),
    )?)
}

struct GeneFile {
    path: PathBuf,
    /// The mod it comes from.
    origin: String,
}

fn find_base_folder(executable: &Path) -> Result<PathBuf> {
    let folders = executable.ancestors().skip(1).take(5);
    let mut candidates = folders.map(|folder| folder.join("game").join(GENE_FOLDER));
    Ok(candidates.find(|folder| folder.is_dir()).ok_or_else(|| {
        dna_error(
            "CK3’s base-game gene files were not found. Check the detected installation path.",
        )
    })?)
}

/// Adds the gene files of a folder by name. A file of a mod replaces an earlier one of that name.
fn add_gene_files(
    files: &mut BTreeMap<String, GeneFile>,
    folder: &Path,
    origin: &str,
) -> Result<()> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if is_missing(&error) => return Ok(()),
        Err(error) => return Err(unreadable(folder, &error).into()),
    };
    for entry in entries {
        let entry = entry.map_err(|error| unreadable(folder, &error))?;
        let is_file = entry
            .file_type()
            .map_err(|error| unreadable(&entry.path(), &error))?
            .is_file();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if is_file && name.ends_with(".txt") {
            files.insert(
                name,
                GeneFile {
                    path: entry.path(),
                    origin: origin.to_owned(),
                },
            );
        }
    }
    Ok(())
}

struct EnabledMods {
    user_data: PathBuf,
    /// Paths of descriptors within the user-data folder.
    entries: Vec<String>,
    configuration: String,
}

/// Reads the mods that the launcher enabled. `None` if the launcher has no configuration.
fn read_enabled_mods(user_data: &[PathBuf]) -> Result<Option<EnabledMods>> {
    for folder in user_data {
        let Some(text) = read_if_present(&folder.join("dlc_load.json"))? else {
            continue;
        };
        if text.len() > MAX_CONFIGURATION {
            return Err(dna_error("CK3’s enabled-mod configuration is too large.").into());
        }
        let configuration: Value = serde_json::from_str(&text).map_err(|_| {
            dna_error("CK3’s enabled-mod configuration is unreadable. The live gene catalog cannot be verified.")
        })?;
        let entries = configuration["enabled_mods"].as_array();
        let entries = entries
            .filter(|entries| entries.len() <= MAX_MODS)
            .ok_or_else(|| {
                dna_error("CK3’s enabled-mod configuration has no valid enabled_mods list.")
            })?;
        let entries = entries
            .iter()
            .map(|entry| entry.as_str().map(str::to_owned));
        let entries = entries
            .collect::<Option<_>>()
            .ok_or_else(invalid_descriptor_path)?;
        let user_data = folder.clone();
        return Ok(Some(EnabledMods {
            user_data,
            entries,
            configuration: text,
        }));
    }
    Ok(None)
}

fn invalid_descriptor_path() -> String {
    dna_error("CK3’s enabled-mod list contains an invalid descriptor path.")
}

fn descriptor_path(user_data: &Path, entry: &str) -> Result<PathBuf> {
    let starts_elsewhere = Path::new(entry)
        .components()
        .any(|part| matches!(part, Component::Prefix(_) | Component::RootDir));
    if entry.trim().is_empty() || entry.len() > 1000 || starts_elsewhere {
        return Err(invalid_descriptor_path().into());
    }
    if leads_upwards(entry) {
        let problem = "CK3’s enabled-mod list contains an unsafe descriptor path.";
        return Err(dna_error(problem).into());
    }
    let path = user_data.join(entry);
    if !is_within(user_data, &path) {
        let problem = "CK3’s enabled-mod descriptor is outside its user-data folder.";
        return Err(dna_error(problem).into());
    }
    Ok(path)
}

/// The folders that relative mod paths may lead into: the installation, the user data and Workshop.
fn known_mod_folders(base: &Path, user_data: &Path) -> Vec<PathBuf> {
    let mut folders = vec![user_data.to_owned()];
    if let Some(installation) = base.ancestors().nth(3) {
        folders.push(installation.to_owned());
        let mut parents = installation.ancestors().skip(1);
        if let (Some(common), Some(steam)) = (parents.next(), parents.next())
            && file_name(common).eq_ignore_ascii_case("common")
            && file_name(steam).eq_ignore_ascii_case("steamapps")
        {
            folders.push(steam.join("workshop"));
        }
    }
    folders
}

/// What a `.mod` file tells about its mod.
struct Descriptor {
    name: String,
    path: String,
    replaces_genes: bool,
}

impl Descriptor {
    fn parse(text: &str, name: &str) -> Result<Self> {
        if text.len() > MAX_CONFIGURATION {
            return Err(
                dna_error(format_args!("the mod descriptor “{name}” is too large.")).into(),
            );
        }
        let properties = parse_script(text)?;
        let values = |key: &'static str| {
            properties
                .iter()
                .filter(move |node| node.key == Some(key))
                .filter_map(Node::value)
        };
        let mut paths = values("path").map(str::trim);
        let (Some(path), None) = (paths.next().filter(|path| !path.is_empty()), paths.next())
        else {
            return Err(dna_error(format_args!(
                "the enabled mod descriptor “{name}” has no unique installation path."
            ))
            .into());
        };
        let replaces_genes = values("replace_path").any(|path| {
            let path = path.replace('\\', "/").to_lowercase();
            matches!(path.trim_end_matches('/'), "common" | "common/genes")
        });
        Ok(Self {
            name: name.to_owned(),
            path: path.to_owned(),
            replaces_genes,
        })
    }

    /// The folder of the mod. Like CK3, this looks for relative paths in the user-data folder.
    fn folder(&self, user_data: &Path, allowed: &[PathBuf]) -> Result<PathBuf> {
        let name = &self.name;
        if leads_upwards(&self.path) {
            return Err(dna_error(format_args!(
                "the enabled mod descriptor “{name}” contains an unsafe installation path."
            ))
            .into());
        }
        let folder = user_data.join(&self.path);
        /* Absolute paths are CK3's own way to name both Workshop and local development mods.
        Relative paths, however, must stay in a known mod folder. */
        let is_absolute = Path::new(&self.path).is_absolute();
        if !is_absolute && !allowed.iter().any(|allowed| is_within(allowed, &folder)) {
            return Err(dna_error(format_args!("the enabled mod descriptor “{name}” points outside the installation, user-data, or Workshop mod folders.")).into());
        }
        Ok(folder)
    }
}

fn leads_upwards(path: &str) -> bool {
    path.split(['/', '\\']).any(|part| part == "..")
}

/// Compares names only, so it also works for paths that do not exist.
fn is_within(folder: &Path, path: &Path) -> bool {
    match (std::path::absolute(folder), std::path::absolute(path)) {
        (Ok(folder), Ok(path)) => lower_case(&path).starts_with(lower_case(&folder)),
        _ => false,
    }
}

/// Windows ignores case in paths.
fn lower_case(path: &Path) -> PathBuf {
    path.to_string_lossy().to_lowercase().into()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn read_if_present(path: &Path) -> Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(error) if is_missing(&error) => Ok(None),
        Err(error) => Err(unreadable(path, &error).into()),
    }
}

fn is_missing(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

fn unreadable(path: &Path, error: &io::Error) -> String {
    dna_error(format_args!(
        "“{}” could not be read. {error}",
        file_name(path)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::{RUNNING, TestFolder};

    const FIRST: &str = "user/mod/first.mod";

    /// An installation, and two mods outside of it that are not enabled yet.
    struct Installation(TestFolder);

    impl Installation {
        fn new() -> Self {
            let folder = TestFolder::new();
            let shape = |name| format!("{name}={{ neg={{ index=0 }} pos={{ index=1 }} }}\n");
            let shapes = |shapes: String| format!("morph_genes={{ {shapes} }}\n");
            let colors = "color_genes={ skin_color={ range={ 0.0 1.0 } list={ { min=0.0 } } } }";
            let accessories = "accessory_genes={ ear_accessory={ none={ index=0 } } }";
            let other_a = "gene_a={ left={ index=7 } right={ index=8 } }\n".to_owned();
            let special = "special_genes={ accessory_genes={ silver_hair={} } }";
            let new_colors = "color_genes={ new_color={} }\n".to_owned();
            for (name, text) in [
                ("game/common/genes/00_color.txt", colors.to_owned()),
                (
                    "game/common/genes/01_morph.txt",
                    shapes(shape("gene_a") + &shape("gene_b")),
                ),
                ("game/common/genes/02_accessory.txt", accessories.to_owned()),
                ("game/common/genes/readme.md", "no gene file".to_owned()),
                (
                    "mods/first/common/genes/01_MORPH.txt",
                    shapes(other_a + &shape("gene_b")),
                ),
                (
                    "mods/first/common/genes/zz_extra.txt",
                    shapes(shape("gene_mod")) + special,
                ),
                (
                    "mods/second/common/genes/new.txt",
                    new_colors + &shapes(shape("new_shape")),
                ),
            ] {
                folder.write(name, text);
            }
            let installation = Self(folder);
            installation.describe(FIRST, "mods/first", "");
            installation.describe("user/mod/second.mod", "mods/second", "common/genes");
            installation
        }

        /// The path of a folder as descriptors have it.
        fn path(&self, folder: &str) -> String {
            self.0.path(folder).to_str().unwrap().replace('\\', "/")
        }

        fn describe(&self, descriptor: &str, folder: &str, replaced: &str) {
            let path = self.path(folder);
            let text = format!(
                "name=\"A mod\"\ntags={{ \"Gameplay\" }}\npath=\"{path}\"\nreplace_path=\"{replaced}\""
            );
            self.0.write(descriptor, text);
        }

        fn enable(&self, mods: &str) {
            self.0.write(
                "user/dlc_load.json",
                format!("{{ \"enabled_mods\": [{mods}] }}"),
            );
        }

        fn load(&self) -> Result<GeneCatalog> {
            let user_data = [self.0.path("elsewhere"), self.0.path("user")];
            load(&self.0.path("binaries/ck3.exe"), &user_data, &RUNNING)
        }

        fn genes(&self) -> Vec<String> {
            self.load()
                .unwrap()
                .genes
                .into_iter()
                .map(|gene| gene.name)
                .collect()
        }

        fn problem(&self) -> String {
            self.load()
                .err()
                .expect("the genes are refused")
                .to_string()
        }
    }

    #[test]
    fn reads_the_installation_without_mods() {
        let installation = Installation::new();
        assert_eq!(
            installation.genes(),
            ["skin_color", "gene_a", "gene_b", "ear_accessory"]
        );
        let hash = installation.load().unwrap().hash;
        installation.enable("");
        assert_eq!(
            installation.genes(),
            ["skin_color", "gene_a", "gene_b", "ear_accessory"]
        );
        assert_ne!(installation.load().unwrap().hash, hash);
    }

    #[test]
    fn a_mod_overrides_files_and_adds_others() {
        let installation = Installation::new();
        installation.enable(r#""mod/first.mod""#);
        let expected = [
            "skin_color",
            "gene_a",
            "gene_b",
            "ear_accessory",
            "gene_mod",
        ];
        assert_eq!(installation.genes(), expected);
        let catalog = installation.load().unwrap();
        assert_eq!(catalog.genes[1].template_index("right"), Some(8));
        assert_eq!(catalog.genes[1].template_index("pos"), None);
    }

    #[test]
    fn a_mod_can_replace_a_whole_folder() {
        let installation = Installation::new();
        installation.enable(r#""mod/first.mod", "mod/second.mod""#);
        assert_eq!(installation.genes(), ["new_color", "new_shape"]);
        installation.enable(r#""mod/second.mod", "mod/first.mod""#);
        let expected = ["gene_a", "gene_b", "new_color", "new_shape", "gene_mod"];
        assert_eq!(installation.genes(), expected, "later mods still add to it");
        installation.enable(r#""mod/first.mod""#);
        installation.describe(FIRST, "mods/first", r"Common\");
        assert_eq!(installation.genes(), ["gene_a", "gene_b", "gene_mod"]);
        installation.describe(FIRST, "mods/without_genes", "common");
        assert!(
            installation
                .problem()
                .contains("removed every raw-DNA gene definition")
        );
    }

    #[test]
    fn never_guesses_which_mods_are_active() {
        let installation = Installation::new();
        for (configuration, expected) in [
            (r#"{"#, "configuration is unreadable"),
            (r#"{}"#, "no valid enabled_mods list"),
            (r#"{ "enabled_mods": 1 }"#, "no valid enabled_mods list"),
            (r#"{ "enabled_mods": [1] }"#, "invalid descriptor path"),
            (r#"{ "enabled_mods": [" "] }"#, "invalid descriptor path"),
            (
                r#"{ "enabled_mods": ["C:/outside.mod"] }"#,
                "invalid descriptor path",
            ),
            (
                r#"{ "enabled_mods": ["C:outside.mod"] }"#,
                "invalid descriptor path",
            ),
            (
                r#"{ "enabled_mods": ["/outside.mod"] }"#,
                "invalid descriptor path",
            ),
            (
                r#"{ "enabled_mods": ["mod\\../../a.mod"] }"#,
                "unsafe descriptor path",
            ),
            (
                r#"{ "enabled_mods": ["mod/missing.mod"] }"#,
                "“missing.mod” was not found",
            ),
        ] {
            installation.0.write("user/dlc_load.json", configuration);
            let problem = installation.problem();
            assert!(problem.contains(expected), "{configuration}: {problem}");
        }
        installation.enable(&vec![r#""mod/first.mod""#; MAX_MODS + 1].join(","));
        assert!(
            installation
                .problem()
                .contains("no valid enabled_mods list")
        );
    }

    #[test]
    fn follows_a_descriptor_only_to_a_mod_folder() {
        let installation = Installation::new();
        installation.enable(r#""mod/first.mod""#);
        let upwards = format!("path=\"{}/../../outside\"", installation.path("mods/first"));
        for (descriptor, expected) in [
            (
                r#"name="A mod""#,
                "“first.mod” has no unique installation path",
            ),
            (r#"path=" ""#, "has no unique installation path"),
            (r#"path="a" path="b""#, "has no unique installation path"),
            (
                r#"path="../../outside""#,
                "contains an unsafe installation path",
            ),
            (&upwards, "contains an unsafe installation path"),
            (r#"path="/outside""#, "points outside the installation"),
            (r#"path="a"#, "unclosed quoted value"),
        ] {
            installation.0.write(FIRST, descriptor);
            let problem = installation.problem();
            assert!(problem.contains(expected), "{descriptor}: {problem}");
        }
        installation.0.write(FIRST, r#"path="mod/inside""#);
        assert_eq!(
            installation.genes().len(),
            4,
            "a mod without genes changes nothing"
        );
        installation.0.write(
            "user/mod/inside/common/genes/a.txt",
            "color_genes={ added={} }",
        );
        assert_eq!(installation.genes().len(), 5);
    }

    #[test]
    fn needs_the_files_of_the_installation() {
        let folder = TestFolder::new();
        let load = || {
            load(&folder.path("binaries/ck3.exe"), &[], &RUNNING)
                .err()
                .unwrap()
        };
        assert!(load().to_string().contains("gene files were not found"));
        folder.write("game/common/genes/readme.md", "no gene file");
        assert!(load().to_string().contains("gene files are empty"));
    }

    #[test]
    fn compares_whole_folder_names() {
        let is_within = |folder: &str, path: &str| is_within(folder.as_ref(), path.as_ref());
        assert!(is_within(r"C:\Games\Mods", r"c:\games\mods\First"));
        assert!(is_within(r"C:\Games\Mods\", "C:/Games/Mods"));
        assert!(!is_within(r"C:\Games\Mods", r"C:\Games\ModsOfOthers"));
        assert!(!is_within(r"C:\Games\Mods", r"C:\Games\Mods\..\Other"));
        let steam = r"D:\Steam\SteamApps\common\Crusader Kings III\game\common\genes";
        let folders = known_mod_folders(steam.as_ref(), r"C:\User".as_ref());
        let expected = [
            r"C:\User",
            r"D:\Steam\SteamApps\common\Crusader Kings III",
            r"D:\Steam\SteamApps\workshop",
        ];
        assert_eq!(folders, expected.map(PathBuf::from));
    }
}
