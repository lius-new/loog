//! Accepted resources and the package with its component file.

use super::*;

/// Data resources of a package after each one was checked on its own. A bad
/// resource is dropped without touching the others or the behaviour (design §6.6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Accepted {
    pub languages: Vec<String>,
    pub themes: Vec<String>,
    pub highlight: Vec<String>,
    pub snippets: Vec<String>,
    pub locales: Vec<String>,
    pub keymaps: Vec<String>,
    /// `(resource id, why it was rejected)`
    pub rejected: Vec<(String, String)>,
}

/// Read a text resource: inside the package after resolving links, readable and not too large.
pub(super) fn read_text(dir: &Path, path: &str) -> Result<String, String> {
    let base = dir.canonicalize().map_err(|e| e.to_string())?;
    let file = dir
        .join(path)
        .canonicalize()
        .map_err(|_| "the file does not exist".to_owned())?;
    if !file.starts_with(&base) {
        return Err("the file is outside the package".to_owned());
    }
    if std::fs::metadata(&file).map_err(|e| e.to_string())?.len() > MAX_RESOURCE_BYTES {
        return Err("the file is too large".to_owned());
    }
    std::fs::read_to_string(&file).map_err(|e| e.to_string())
}

/// Check a data resource: as `read_text`, and valid JSON. Contents are checked again by the
/// subsystem that loads them.
pub(super) fn read_resource(dir: &Path, path: &str) -> Result<String, String> {
    let text = read_text(dir, path)?;
    serde_json::from_str::<serde_json::Value>(&text).map_err(|e| format!("invalid JSON: {e}"))?;
    Ok(text)
}

/// Largest data resource a package may contribute.
pub(super) const MAX_RESOURCE_BYTES: u64 = 1024 * 1024;

/// A theme a package contributes: id, name and the finished palette.
pub(crate) type PackageTheme = (String, String, crate::ui::theme::Palette);

/// Check every data resource on its own. Themes are read completely, so one that
/// names a color wrongly is rejected here with the reason rather than drawn wrong.
pub(super) fn accept_resources(
    dir: &Path,
    manifest: &Manifest,
) -> (
    Accepted,
    Vec<PackageTheme>,
    Vec<PackageSnippets>,
    Vec<crate::features::localization::Locale>,
) {
    let mut accepted = Accepted::default();
    let mut themes = Vec::new();
    let mut snippets = Vec::new();
    let mut locales = Vec::new();
    let c = &manifest.contributes;
    for resource in &c.locales {
        match read_resource(dir, &resource.path)
            .and_then(|text| crate::features::localization::parse(&text))
        {
            Ok(messages) => {
                accepted.locales.push(resource.id.clone());
                locales.push(crate::features::localization::Locale {
                    tag: resource.tag.clone(),
                    label: resource.label.clone(),
                    messages,
                });
            }
            Err(reason) => accepted.rejected.push((resource.id.clone(), reason)),
        }
    }
    for resource in &c.themes {
        match read_resource(dir, &resource.path)
            .and_then(|text| crate::ui::theme_package::parse(&text))
        {
            Ok(parsed) => {
                accepted.themes.push(resource.id.clone());
                let name = if parsed.name.is_empty() {
                    resource.id.clone()
                } else {
                    parsed.name
                };
                themes.push((resource.id.clone(), name, parsed.palette));
            }
            Err(reason) => accepted.rejected.push((resource.id.clone(), reason)),
        }
    }
    for resource in &c.snippets {
        match read_resource(dir, &resource.path)
            .and_then(|text| crate::features::extensions::snippets::parse(&text))
        {
            Ok(file) => {
                accepted.snippets.push(resource.id.clone());
                snippets.push((resource.id.clone(), file));
            }
            Err(reason) => accepted.rejected.push((resource.id.clone(), reason)),
        }
    }
    for resource in &c.languages {
        match crate::infrastructure::language_packs::check_extension_identity(dir, &resource.path) {
            Ok(()) => accepted.languages.push(resource.id.clone()),
            Err(reason) => accepted.rejected.push((resource.id.clone(), reason)),
        }
    }
    for resource in &c.highlight {
        // A highlight resource is a language pack; live discovery loads it
        // (design §6.6.1), so it is held to the rules of a pack here.
        match crate::infrastructure::language_packs::check_extension_pack(dir, &resource.path) {
            Ok(()) => accepted.highlight.push(resource.id.clone()),
            Err(reason) => accepted.rejected.push((resource.id.clone(), reason)),
        }
    }
    (accepted, themes, snippets, locales)
}

/// A snippet file a package contributes, under its resource id.
pub(crate) type PackageSnippets = (String, crate::features::extensions::snippets::File);

pub struct Package {
    pub manifest: Manifest,
    pub icon: Option<std::sync::Arc<crate::infrastructure::extensions::icon::Icon>>,
    pub readme: Option<crate::features::markdown::content::Markup>,
    pub changelog: Option<crate::features::markdown::content::Markup>,
    pub resources: Accepted,
    pub(super) disabled: bool,
    pub(super) resource_revision: u64,
    /// The accepted themes, ready to draw with.
    pub(super) themes: Vec<PackageTheme>,
    /// The accepted snippet files.
    pub(super) snippets: Vec<PackageSnippets>,
    /// The accepted display languages.
    pub(super) locales: Vec<crate::features::localization::Locale>,
    /// The accepted key binding layers.
    pub(super) keymaps: Vec<crate::features::keys::rules::Layer>,
    pub(super) feeds: HashMap<u64, Feed>,
    pub(super) document_views: HashMap<u64, documents::ViewStamp>,
    pub(super) documents_initialized: bool,
    /// The selection last reported to the extension: the focused document and its carets.
    pub(super) last_selection: Option<(u64, Vec<(u64, u64, bool)>)>,
    pub(super) provider_configurations: HashMap<String, loog_extension_host::ProviderConfiguration>,
    pub(super) provider_revision: u64,
    pub(super) pending_saved: HashMap<FileId, crate::domain::document::SaveSnapshot>,
    pub(super) pending_files: Vec<loog_extension_host::WorkspaceFileChange>,
    /// Resolved setting values (JSON text per key) and what could not be used.
    pub(super) resolved: crate::features::extensions::settings::Resolved,
    pub dir: PathBuf,
    pub identity: PackageIdentity,
    pub lifecycle: Lifecycle,
    pub(super) ledger: OperationLedger,
    pub(super) pending: PendingTriggers,
    pub logs: Vec<(u8, String)>,
    pub last_error: Option<String>,
    /// Where the WebAssembly component is on disk. Not held in memory until it activates.
    pub(super) component: Option<ComponentFile>,
    pub(super) code_source: Option<loog_extension_host::CodeSource>,
}

impl Package {
    /// Whether it ships with Loog rather than being installed by the user.
    pub fn is_bundled(&self) -> bool {
        bundled::is_bundled(&self.dir)
    }
}

/// A package's component file and the SHA-256 it had when the package was read.
#[derive(Clone, Debug)]
pub(crate) struct ComponentFile {
    pub(super) path: PathBuf,
    pub(super) sha256: Vec<u8>,
}

impl ComponentFile {
    /// Hash `path` in chunks, feeding the same bytes to `whole`, without keeping them.
    pub(super) fn hash(path: PathBuf, whole: &mut ring::digest::Context) -> std::io::Result<Self> {
        use std::io::Read;
        let mut file = std::fs::File::open(&path)?;
        let mut own = ring::digest::Context::new(&ring::digest::SHA256);
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let read = file.read(&mut chunk)?;
            if read == 0 {
                break;
            }
            own.update(&chunk[..read]);
            whole.update(&chunk[..read]);
        }
        Ok(Self {
            path,
            sha256: own.finish().as_ref().to_vec(),
        })
    }
}

impl ComponentFile {
    /// Reads the component now, refusing a file that is no longer the one the package was
    /// trusted as.
    pub(super) fn read(&self) -> Result<Vec<u8>, String> {
        let bytes = std::fs::read(&self.path).map_err(|error| error.to_string())?;
        if ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref() != self.sha256.as_slice() {
            return Err("the component changed on disk since the package was read".to_owned());
        }
        Ok(bytes)
    }
}

impl Package {
    /// The component bytes, read now. Empty when there is none, or when the file is gone or no
    /// longer the one the package was trusted as; loading empty bytes then fails visibly.
    pub(super) fn read_component(&self) -> Vec<u8> {
        let Some(file) = &self.component else {
            return Vec::new();
        };
        file.read().unwrap_or_else(|error| {
            eprintln!("{}: {error}", file.path.display());
            Vec::new()
        })
    }
}

/// The key binding layers a package contributes. One that cannot be read as a whole is
/// rejected with its reason; problems in single entries are reported and the rest loads.
pub(super) fn accept_keymaps(
    dir: &Path,
    manifest: &Manifest,
    accepted: &mut Accepted,
) -> Vec<crate::features::keys::rules::Layer> {
    let mut layers = Vec::new();
    for keymap in &manifest.contributes.keymaps {
        let loaded = read_text(dir, &keymap.path).and_then(|text| {
            crate::features::keys::load::load_contributed(
                &text,
                &keymap.id,
                &keymap.title,
                &crate::features::keys::focus_path::VOCABULARY,
            )
        });
        match loaded {
            Ok(loaded) => {
                accepted.keymaps.push(keymap.id.clone());
                for problem in loaded.problems {
                    accepted.rejected.push((keymap.id.clone(), problem));
                }
                layers.push(loaded.layer);
            }
            Err(reason) => accepted.rejected.push((keymap.id.clone(), reason)),
        }
    }
    layers
}
