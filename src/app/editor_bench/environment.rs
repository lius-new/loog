//! What a benchmark run measures against: the file, the extensions that are installed
//! and the highlighting the file is expected to get.
//!
//! The scripted steps are the same for every environment, so two reports of one file
//! with and without an extension compare like for like. An environment is a JSON file:
//!
//! ```json
//! {
//!   "name": "go with the Go extension",
//!   "fixture": "big.go",
//!   "language": "go",
//!   "grammar": true,
//!   "extensions": ["../packs/loog.lang.go"]
//! }
//! ```
//!
//! Relative paths are read from the folder of the environment file. `extensions` are
//! unpacked package folders; they are copied into the run's isolated profile and
//! enabled there. `language` and `grammar` say what the opened file must resolve to
//! before measuring starts (`grammar` false is the built-in fallback), so a run in
//! the wrong environment fails instead of reporting the wrong numbers.

use crate::features::extensions::manifest::Manifest;
use crate::infrastructure::extensions::state::{self, Source};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    #[serde(default)]
    name: Option<String>,
    fixture: PathBuf,
    language: String,
    #[serde(default)]
    grammar: bool,
    #[serde(default)]
    extensions: Vec<PathBuf>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Environment {
    pub name: String,
    #[serde(skip)]
    pub fixture: PathBuf,
    /// The language the opened file must resolve to.
    pub language: String,
    /// Whether that language must have a grammar; false is the built-in fallback.
    pub grammar: bool,
    #[serde(skip)]
    extensions: Vec<PathBuf>,
    /// The extensions installed into the profile, as `id@version`.
    pub installed: Vec<String>,
}

impl Environment {
    /// The environment of an environment file.
    pub(super) fn from_file(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let spec = serde_json::from_str::<Spec>(&text)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let base = path.parent().unwrap_or(Path::new("."));
        let resolve = |relative: PathBuf| {
            if relative.is_absolute() {
                relative
            } else {
                base.join(relative)
            }
        };
        let name = spec.name.unwrap_or_else(|| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        Self::new(
            name,
            resolve(spec.fixture),
            spec.language,
            spec.grammar,
            spec.extensions.into_iter().map(resolve).collect(),
        )
    }

    /// A Go file with no extension: the built-in fallback.
    pub(super) fn fallback_go(fixture: PathBuf) -> Result<Self, String> {
        if !fixture.extension().is_some_and(|ext| ext == "go") {
            return Err("LOOG_EDITOR_BENCH_FILE must name an existing .go fixture".into());
        }
        Self::new("fallback".into(), fixture, "go".into(), false, Vec::new())
    }

    fn new(
        name: String,
        fixture: PathBuf,
        language: String,
        grammar: bool,
        extensions: Vec<PathBuf>,
    ) -> Result<Self, String> {
        if !fixture.is_file() {
            return Err(format!("the fixture {} is not a file", fixture.display()));
        }
        for extension in &extensions {
            if !extension.join("manifest.json").is_file() {
                return Err(format!(
                    "{} is not an unpacked extension (no manifest.json)",
                    extension.display()
                ));
            }
        }
        Ok(Self {
            name,
            fixture,
            language,
            grammar,
            extensions,
            installed: Vec::new(),
        })
    }

    /// Installs the extensions into the profile the run uses, enabled.
    pub(super) fn install(&mut self, profile: &Path) -> Result<(), String> {
        let root = profile.join("resources").join("extensions");
        for folder in &self.extensions {
            let text = std::fs::read_to_string(folder.join("manifest.json"))
                .map_err(|error| format!("{}: {error}", folder.display()))?;
            let manifest = Manifest::parse(&text)
                .map_err(|error| format!("{}: {error:?}", folder.display()))?;
            copy_dir(
                folder,
                &state::version_dir(&root, &manifest.id, &manifest.version),
            )
            .map_err(|error| format!("cannot install {}: {error}", manifest.id))?;
            state::record_install(
                &root,
                &manifest.id,
                &manifest.version,
                Source::File {
                    sha256: "editor-bench".into(),
                    file: None,
                },
            )?;
            self.installed
                .push(format!("{}@{}", manifest.id, manifest.version));
        }
        Ok(())
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "loog-bench-env-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn an_environment_file_resolves_paths_from_its_own_folder() {
        let dir = folder("spec");
        std::fs::write(dir.join("big.rs"), "fn main() {}\n").unwrap();
        std::fs::create_dir_all(dir.join("pack")).unwrap();
        std::fs::write(dir.join("pack").join("manifest.json"), "{}").unwrap();
        let file = dir.join("rust.json");
        std::fs::write(
            &file,
            r#"{"fixture":"big.rs","language":"rust","grammar":true,"extensions":["pack"]}"#,
        )
        .unwrap();
        let environment = Environment::from_file(&file).unwrap();
        assert_eq!(environment.name, "rust");
        assert_eq!(environment.fixture, dir.join("big.rs"));
        assert!(environment.grammar);
        assert_eq!(environment.extensions, [dir.join("pack")]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_missing_fixture_or_a_folder_that_is_no_extension_is_refused() {
        let dir = folder("bad");
        std::fs::write(
            dir.join("a.json"),
            r#"{"fixture":"none.rs","language":"rust"}"#,
        )
        .unwrap();
        assert!(
            Environment::from_file(&dir.join("a.json"))
                .unwrap_err()
                .contains("not a file")
        );
        std::fs::write(dir.join("big.rs"), "x").unwrap();
        std::fs::write(
            dir.join("b.json"),
            r#"{"fixture":"big.rs","language":"rust","extensions":["empty"]}"#,
        )
        .unwrap();
        assert!(
            Environment::from_file(&dir.join("b.json"))
                .unwrap_err()
                .contains("no manifest.json")
        );
        // A key that is misspelled would otherwise silently measure the wrong thing.
        std::fs::write(
            dir.join("c.json"),
            r#"{"fixture":"big.rs","language":"rust","extension":[]}"#,
        )
        .unwrap();
        assert!(Environment::from_file(&dir.join("c.json")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_shorthand_is_the_fallback_for_a_go_file_only() {
        let dir = folder("go");
        std::fs::write(dir.join("a.go"), "package a\n").unwrap();
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        let go = Environment::fallback_go(dir.join("a.go")).unwrap();
        assert_eq!((go.language.as_str(), go.grammar), ("go", false));
        assert!(Environment::fallback_go(dir.join("a.txt")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod install_tests {
    use super::*;

    #[test]
    fn installing_puts_the_extension_where_the_application_looks_for_it() {
        let dir = std::env::temp_dir().join(format!("loog-bench-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("pack").join("queries")).unwrap();
        std::fs::write(
            dir.join("pack").join("manifest.json"),
            r#"{"schema":1,"id":"demo.lang","version":"1.2.3"}"#,
        )
        .unwrap();
        std::fs::write(dir.join("pack").join("queries").join("a.scm"), "x").unwrap();
        std::fs::write(dir.join("a.rs"), "fn a() {}\n").unwrap();
        let mut environment = Environment::new(
            "t".into(),
            dir.join("a.rs"),
            "rust".into(),
            true,
            vec![dir.join("pack")],
        )
        .unwrap();
        let profile = dir.join("profile");
        environment.install(&profile).unwrap();
        assert_eq!(environment.installed, ["demo.lang@1.2.3"]);
        let root = profile.join("resources").join("extensions");
        assert_eq!(
            state::folders(&root, true),
            [state::version_dir(&root, "demo.lang", "1.2.3")]
        );
        assert!(
            state::version_dir(&root, "demo.lang", "1.2.3")
                .join("queries")
                .join("a.scm")
                .is_file()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
