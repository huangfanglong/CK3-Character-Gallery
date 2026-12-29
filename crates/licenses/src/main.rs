//! Collects the licenses of the program and of everything it contains, for Help → Licenses.
//!
//! `cargo run -p licenses` writes them to `assets/LICENSES.txt`. With `-- --check` it only says
//! whether that file is up to date. Both fail if something has a license that is not allowed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use serde_json::Value;

const PROGRAM: &str = "ck3-character-gallery";
const PLATFORM: &str = "x86_64-pc-windows-msvc";

/// All of these allow to share the program without its source code.
const ALLOWED: [&str; 9] = [
    "0BSD",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "MIT",
    "OFL-1.1",
    "Unicode-3.0",
    "Zlib",
];

/// Comes after the program's own license.
const INTRODUCTION: &str = "\
The program contains the following software and fonts.
Their authors share them under the licenses below.
";

struct Package {
    name: String,
    version: String,
    license: String,
    folder: PathBuf,
}

fn main() -> ExitCode {
    let only_check = std::env::args().any(|argument| argument == "--check");
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let file = project.join("assets/LICENSES.txt");
    match collect(&project) {
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
        Ok(text) if only_check => {
            let current = fs::read_to_string(file).unwrap_or_default();
            if current.replace("\r\n", "\n") == text {
                println!("assets/LICENSES.txt is up to date.");
                return ExitCode::SUCCESS;
            }
            eprintln!("assets/LICENSES.txt is out of date. Update it with: cargo run -p licenses");
            ExitCode::FAILURE
        }
        Ok(text) => match fs::write(file, text) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("assets/LICENSES.txt could not be written: {error}");
                ExitCode::FAILURE
            }
        },
    }
}

fn collect(project: &Path) -> Result<String, String> {
    let packages = shipped_packages(project)?;
    let forbidden: Vec<String> = packages
        .iter()
        .filter(|package| !is_allowed(&package.license))
        .map(|package| format!("{} {}: {}", package.name, package.version, package.license))
        .collect();
    if !forbidden.is_empty() {
        return Err(format!(
            "These licenses are not allowed:\n{}",
            forbidden.join("\n")
        ));
    }

    let mut texts: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut add = |file: &Path, name: String| {
        let text = read(file)?;
        texts.entry(text).or_default().insert(name);
        Ok::<_, String>(())
    };
    add(
        &project.join("assets/MANROPE-LICENSE.txt"),
        "Manrope".into(),
    )?;
    add(
        &project.join("assets/DISTORTION-WAVES-LICENSE.txt"),
        "distortion-waves 0.1.0".into(),
    )?;
    /* Rune falls back to a font that it brings along. The license of that one lies beside the
    font, not beside the package. */
    if let Some(fonts) = packages.iter().find(|p| p.name == "rune-text-fonts") {
        let license = fonts.folder.join("assets/Inter-LICENSE.txt");
        add(&license, "Inter".into())?;
    }
    for package in &packages {
        let files = license_files(package);
        if files.is_empty() {
            let Package { name, version, .. } = package;
            return Err(format!(
                "{name} {version} comes without the text of its license."
            ));
        }
        for file in files {
            add(&file, format!("{} {}", package.name, package.version))?;
        }
    }

    let mut parts: Vec<(Vec<String>, String)> = texts
        .into_iter()
        .map(|(text, names)| (names.into_iter().collect(), text))
        .collect();
    parts.sort();
    let own = read(&project.join("LICENSE"))?;
    let mut result = format!("CK3 Character Gallery\n\n{own}\n\n\n{INTRODUCTION}");
    for (names, text) in parts {
        let line = "=".repeat(80);
        result += &format!("\n{line}\n{}\n{line}\n\n{text}\n", names.join("\n"));
    }
    Ok(result)
}

/// Everything from others that is part of the program itself. What only helps to build it, such
/// as macros, is not.
fn shipped_packages(project: &Path) -> Result<Vec<Package>, String> {
    let output = Command::new(std::env::var_os("CARGO").unwrap_or("cargo".into()))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--filter-platform",
            PLATFORM,
        ])
        .current_dir(project)
        .output()
        .map_err(|error| format!("cargo could not be started: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let metadata: Value =
        serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;
    let by_id = |list: &Value| -> BTreeMap<String, Value> {
        let entries = list.as_array().into_iter().flatten();
        entries
            .map(|entry| (words(&entry["id"]), entry.clone()))
            .collect()
    };
    let packages = by_id(&metadata["packages"]);
    let nodes = by_id(&metadata["resolve"]["nodes"]);
    let program = packages
        .iter()
        .find(|(_, package)| package["name"] == PROGRAM);
    let (program, _) = program.ok_or("The program itself is missing.")?;

    let mut open = vec![program.clone()];
    let mut seen = BTreeSet::new();
    let mut shipped = Vec::new();
    while let Some(id) = open.pop() {
        let package = &packages[&id];
        let is_macro = package["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|target| {
                target["kind"]
                    .as_array()
                    .is_some_and(|kinds| kinds.iter().any(|k| k == "proc-macro"))
            });
        if is_macro || !seen.insert(id.clone()) {
            continue;
        }
        if !package["source"].is_null() {
            let manifest = PathBuf::from(words(&package["manifest_path"]));
            shipped.push(Package {
                name: words(&package["name"]),
                version: words(&package["version"]),
                license: words(&package["license"]),
                folder: manifest.parent().map(Path::to_owned).unwrap_or_default(),
            });
        }
        for dependency in nodes[&id]["deps"].as_array().into_iter().flatten() {
            let mut kinds = dependency["dep_kinds"].as_array().into_iter().flatten();
            if kinds.any(|kind| kind["kind"].is_null()) {
                open.push(words(&dependency["pkg"]));
            }
        }
    }
    shipped.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    Ok(shipped)
}

fn words(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// Understands expressions such as `(MIT OR Apache-2.0) AND Unicode-3.0`.
fn is_allowed(license: &str) -> bool {
    license.split(" AND ").all(|part| {
        let part = part.trim_matches(['(', ')']);
        part.split(" OR ").any(|name| ALLOWED.contains(&name))
    })
}

/// The files with the licenses of a package. If one may choose, that is the MIT license.
fn license_files(package: &Package) -> Vec<PathBuf> {
    let mut folder = package.folder.clone();
    loop {
        let entries = fs::read_dir(&folder).into_iter().flatten().flatten();
        let mut files: Vec<PathBuf> = entries
            .map(|entry| entry.path())
            .filter(|path| path.is_file() && is_license(path))
            .collect();
        files.sort();
        let is_mit = |path: &&PathBuf| path.to_string_lossy().to_uppercase().contains("-MIT");
        if !package.license.contains(" AND ")
            && let Some(mit) = files.iter().find(is_mit)
        {
            return vec![mit.clone()];
        }
        /* A package from a repository with many of them has its license at the top. */
        let is_top = folder.join(".git").exists() || folder.join("Cargo.lock").exists();
        if !files.is_empty() || is_top || !folder.pop() {
            return files;
        }
    }
}

fn is_license(path: &Path) -> bool {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_uppercase();
    let starts = [
        "LICENSE",
        "LICENCE",
        "COPYING",
        "NOTICE",
        "UNLICENSE",
        "THIRD_PARTY",
    ];
    starts.iter().any(|start| name.starts_with(start)) && !name.ends_with(".RS")
}

fn read(file: &Path) -> Result<String, String> {
    let bytes = fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    let text = text.trim_start_matches('\u{feff}').trim_matches('\n');
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::is_allowed;

    #[test]
    fn the_fonts_in_the_program_are_listed() {
        let list = include_str!("../../../assets/LICENSES.txt");
        for font in ["Manrope", "Inter"] {
            let owner = format!("The {font} Project Authors");
            assert!(list.contains(&owner), "the license of {font} is missing");
        }
    }

    #[test]
    fn a_license_is_allowed_if_one_may_choose_an_allowed_one() {
        assert!(is_allowed("MIT"));
        assert!(is_allowed("GPL-3.0 OR MIT"));
        assert!(is_allowed("(MIT OR Apache-2.0) AND Unicode-3.0"));
        assert!(!is_allowed("(MIT OR Apache-2.0) AND GPL-3.0"));
        assert!(!is_allowed("GPL-3.0"));
        assert!(!is_allowed(""));
    }
}
