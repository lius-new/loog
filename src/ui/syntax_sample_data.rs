//! One rich sample per built-in language, ASCII only, for the palette probe.
//! The names are the descriptions' names in `domain::language::fallback`; the
//! texts live in `syntax_samples/<name>.sample` so they can be opened, edited
//! and rendered without a compile (`LOOG_SHEET_DIR`).

macro_rules! samples {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_str!(concat!("syntax_samples/", $name, ".sample")))),*]
    };
}

pub(crate) const SAMPLES: &[(&str, &str)] = samples![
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
];

#[cfg(test)]
mod tests {
    use super::SAMPLES;
    use crate::domain::language::fallback::DESCRIPTIONS;

    #[test]
    fn every_built_in_description_has_a_sample_and_the_other_way_round() {
        for (name, _) in DESCRIPTIONS {
            assert!(
                SAMPLES.iter().any(|(sample, _)| sample == name),
                "no sample for `{name}`"
            );
        }
        for (name, _) in SAMPLES {
            assert!(
                DESCRIPTIONS
                    .iter()
                    .any(|(description, _)| description == name),
                "a sample for `{name}`, which is not a built-in description"
            );
        }
    }

    #[test]
    fn the_samples_are_ascii_and_rich_enough_to_cover_a_language() {
        for (name, text) in SAMPLES {
            assert!(
                text.is_ascii(),
                "`{name}` sample holds a non-ASCII character"
            );
            assert!(
                text.lines().count() >= 20,
                "`{name}` sample is too short to cover the language"
            );
        }
    }
}
