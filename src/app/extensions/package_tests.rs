//! Packages with key bindings, and the examples shipped with the repository,
//! loaded the way the application loads them.
use super::*;
use std::path::Path;

fn samples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/extensions/packages")
}
fn service(name: &str) -> ExtensionService {
    ExtensionService::new(
        std::env::temp_dir().join(format!("loog-ext-cache-{name}-{}", std::process::id())),
    )
}

#[test]
fn a_package_contributes_a_key_layer_between_loog_and_vim_and_losing_the_package_removes_it() {
    use crate::features::keys::{active, rules::Keymap};
    let ids = |keymap: &Keymap| -> Vec<String> {
        keymap.layers().iter().map(|l| l.info.id.clone()).collect()
    };
    let package = samples().join("loog-sample-keys");
    let mut service = service("sample-keys");
    let id = service.load_package(&package).unwrap();
    let loaded = service.package(&id).unwrap();
    assert_eq!(loaded.resources.keymaps, ["loog.sample-keys.scheme"]);
    // The unknown action is reported for its layer; the file with a header is rejected whole.
    let rejected: Vec<&str> = loaded
        .resources
        .rejected
        .iter()
        .map(|(id, _)| id.as_str())
        .collect();
    assert_eq!(
        rejected,
        ["loog.sample-keys.scheme", "loog.sample-keys.broken"]
    );

    let layers = service.keymap_layers();
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].info.id, "ext:loog.sample-keys.scheme");
    assert_eq!(layers[0].info.title, "Sample keys");
    assert_eq!(
        layers[0].entries.len(),
        1,
        "only the entry with a known action loads"
    );

    let mut parts = vec![crate::features::keys::load::base_layer()];
    parts.extend(layers);
    parts.push(crate::features::keys::load::vim_layer());
    assert_eq!(
        ids(&Keymap::new(parts)),
        ["loog", "ext:loog.sample-keys.scheme", "vim"]
    );
    // Installing is what the window sees; removing the package empties the contribution.
    active::set_contributed(service.keymap_layers());
    assert!(ids(&active::current()).contains(&"ext:loog.sample-keys.scheme".to_owned()));
    active::set_contributed(Vec::new());
    assert!(!ids(&active::current()).contains(&"ext:loog.sample-keys.scheme".to_owned()));
}

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/extensions")
}

#[test]
fn examples_every_manifest_is_valid_and_every_contributed_key_layer_loads_without_problems() {
    use crate::features::extensions::manifest::Manifest;
    use crate::features::keys::{focus_path::VOCABULARY, load::load_contributed};
    let mut seen = 0;
    for entry in std::fs::read_dir(examples()).unwrap().flatten() {
        let dir = entry.path();
        let Ok(source) = std::fs::read_to_string(dir.join("manifest.json")) else {
            continue;
        };
        let manifest =
            Manifest::parse(&source).unwrap_or_else(|error| panic!("{}: {error}", dir.display()));
        for keymap in &manifest.contributes.keymaps {
            let text = std::fs::read_to_string(dir.join(&keymap.path)).unwrap();
            let loaded = load_contributed(&text, &keymap.id, &keymap.title, &VOCABULARY)
                .unwrap_or_else(|error| panic!("{}: {error}", keymap.id));
            assert!(
                loaded.problems.is_empty(),
                "{}: {:?}",
                keymap.id,
                loaded.problems
            );
            assert!(!loaded.layer.entries.is_empty(), "{}", keymap.id);
        }
        for field in [&manifest.icon, &manifest.readme, &manifest.changelog] {
            let path = field
                .as_deref()
                .expect("a packable example names its icon and documents");
            assert!(dir.join(path).is_file(), "{}: {path}", dir.display());
        }
        seen += 1;
    }
    assert_eq!(
        seen, 6,
        "keys-scheme, modal-keys, ui-gallery, component-gallery, command-hub and task-list"
    );
}

#[test]
fn examples_the_data_only_example_loads_as_a_package_and_adds_its_layer() {
    let mut service = service("example-keys");
    let id = service
        .load_package(&examples().join("keys-scheme"))
        .unwrap();
    let loaded = service.package(&id).unwrap();
    assert!(
        loaded.resources.rejected.is_empty(),
        "{:?}",
        loaded.resources.rejected
    );
    let layers = service.keymap_layers();
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].info.id, "ext:example.keys-scheme.layer");
}
