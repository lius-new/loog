//! Descriptions of common languages that need no extension: how files are
//! recognised and the rules for the generic highlighter, which colours them
//! without a grammar, a language pack or a download. They name no grammar and
//! no language service.
//!
//! This is the lowest layer. A language an installed extension describes (by name,
//! alias or file rule) replaces the entry here; see `registry_with_identities` in
//! `infrastructure::language_packs`. Nothing here depends on which extensions ship
//! with the application.
//!
//! Each description is a file in `fallback/`; its `highlight` entry is what the
//! built-in highlighter reads (see `features::syntax::generic`).

macro_rules! descriptions {
    ($($name:literal),* $(,)?) => {
        /// `(file stem, description JSON)`; the stem equals the description's `name`.
        pub(crate) static DESCRIPTIONS: &[(&str, &str)] = &[
            $(($name, include_str!(concat!("fallback/", $name, ".json")))),*
        ];
    };
}

descriptions!(
    "c",
    "cmake",
    "cpp",
    "csharp",
    "css",
    "dart",
    "diff",
    "dockerfile",
    "elixir",
    "erlang",
    "fish",
    "gitattributes",
    "gitcommit",
    "gitconfig",
    "gitignore",
    "go",
    "graphql",
    "haskell",
    "hcl",
    "html",
    "ini",
    "java",
    "javascript",
    "json",
    "json5",
    "julia",
    "kotlin",
    "latex",
    "less",
    "lua",
    "makefile",
    "markdown",
    "nginx",
    "nix",
    "objc",
    "ocaml",
    "perl",
    "php",
    "powershell",
    "protobuf",
    "python",
    "r",
    "rst",
    "ruby",
    "rust",
    "scala",
    "scss",
    "shell",
    "sql",
    "svelte",
    "swift",
    "toml",
    "typescript",
    "typst",
    "vue",
    "xml",
    "yaml",
    "zig",
);

#[cfg(test)]
mod tests {
    use crate::domain::language::Registry;
    use crate::domain::language::fallback::DESCRIPTIONS;
    use std::path::Path;

    const PLAIN: (&str, &str) = (
        "plaintext",
        r#"{"name":"plaintext","display_name":"Plain Text","badge":"TXT","variants":[{"id":"plaintext"}]}"#,
    );

    #[test]
    fn the_fallback_descriptions_build_a_registry_and_recognise_common_files() {
        let mut sources = vec![PLAIN];
        sources.extend(DESCRIPTIONS.iter().copied());
        let registry = Registry::from_sources(&sources, &[]).expect("valid descriptions");
        let name = |path: &str| {
            registry
                .resolve_path(Path::new(path))
                .definition()
                .name
                .to_string()
        };
        for (path, expected) in [
            ("A.java", "java"),
            ("a.js", "javascript"),
            ("a.tsx", "typescript"),
            ("a.py", "python"),
            ("a.go", "go"),
            ("a.rs", "rust"),
            ("a.css", "css"),
            ("a.html", "html"),
            ("a.json", "json"),
            ("README.md", "markdown"),
            ("Dockerfile", "dockerfile"),
            ("Makefile", "makefile"),
            ("Cargo.lock", "toml"),
            ("CMakeLists.txt", "cmake"),
            (".gitignore", "gitignore"),
            (".gitattributes", "gitattributes"),
            (".gitconfig", "gitconfig"),
            ("COMMIT_EDITMSG", "gitcommit"),
            ("a.patch", "diff"),
            ("a.vue", "vue"),
            ("a.svelte", "svelte"),
            ("a.zig", "zig"),
            ("main.tf", "hcl"),
            ("notes.txt", "plaintext"),
            ("a.unknown", "plaintext"),
        ] {
            assert_eq!(name(path), expected, "{path}");
        }
    }

    /// The languages the language packs cover, by the names they claim files under.
    #[test]
    fn every_language_with_a_pack_has_a_built_in_description() {
        let registry = {
            let mut sources = vec![PLAIN];
            sources.extend(DESCRIPTIONS.iter().copied());
            Registry::from_sources(&sources, &[]).expect("valid descriptions")
        };
        let packs = [
            "bash",
            "c",
            "cmake",
            "cpp",
            "csharp",
            "css",
            "dart",
            "diff",
            "dockerfile",
            "elixir",
            "erlang",
            "fish",
            "gitattributes",
            "gitcommit",
            "gitconfig",
            "gitignore",
            "go",
            "graphql",
            "haskell",
            "hcl",
            "html",
            "ini",
            "java",
            "javascript",
            "json",
            "json5",
            "julia",
            "kotlin",
            "latex",
            "lua",
            "make",
            "markdown",
            "nginx",
            "nix",
            "objc",
            "ocaml",
            "perl",
            "php",
            "powershell",
            "protobuf",
            "python",
            "r",
            "rst",
            "ruby",
            "rust",
            "scala",
            "scss",
            "sql",
            "svelte",
            "swift",
            "toml",
            "typescript",
            "typst",
            "vue",
            "xml",
            "yaml",
            "zig",
        ];
        assert_eq!(packs.len(), 57);
        for pack in packs {
            assert!(
                registry.language_by_name(pack).is_some(),
                "no built-in description answers to `{pack}`"
            );
        }
    }
}
