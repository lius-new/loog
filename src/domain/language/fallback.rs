//! Descriptions of common languages that need no extension: how files are
//! recognised and the rules for the generic highlighter, which colours comments,
//! strings, numbers and a few words. They name no grammar and no language service.
//!
//! This is the lowest layer. A language an installed extension describes (by name,
//! alias or file rule) replaces the entry here; see `registry_with_identities` in
//! `infrastructure::language_packs`. Nothing here depends on which extensions ship
//! with the application.
//!
//! A language whose name is in the generic highlighter's list of data and markup
//! languages (Markdown, JSON, YAML, TOML, INI, HTML, CSS, XML) gets no keyword
//! colouring unless it lists words, so those entries list none.

/// `(file stem, description JSON)`; the stem equals the description's `name`.
pub(crate) static DESCRIPTIONS: &[(&str, &str)] = &[
    // The languages most files are written in, with their own word lists.
    (
        "java",
        r##"{"name":"java","display_name":"Java","badge":"JAVA","comments":{"line":"//","block":["/*","*/"]},"highlight":{"keywords":["abstract","assert","boolean","break","byte","case","catch","char","class","const","continue","default","do","double","else","enum","extends","final","finally","float","for","if","implements","import","instanceof","int","interface","long","native","new","package","private","protected","public","return","short","static","super","switch","synchronized","this","throw","throws","try","var","void","volatile","while","yield"],"constants":["true","false","null"],"strings":["\"","'"]},"variants":[{"id":"java"}],"files":[{"extensions":["java"],"variant":"java"}]}"##,
    ),
    (
        "javascript",
        r##"{"name":"javascript","display_name":"JavaScript","badge":"JS","aliases":["js","jsx"],"comments":{"line":"//","block":["/*","*/"]},"highlight":{"keywords":["async","await","break","case","catch","class","const","continue","debugger","default","delete","do","else","export","extends","finally","for","function","if","import","in","instanceof","let","new","of","return","static","super","switch","this","throw","try","typeof","var","void","while","with","yield"],"constants":["true","false","null","undefined","NaN","Infinity"]},"variants":[{"id":"javascript"}],"files":[{"extensions":["js","jsx","mjs","cjs"],"variant":"javascript"}]}"##,
    ),
    (
        "typescript",
        r##"{"name":"typescript","display_name":"TypeScript","badge":"TS","aliases":["ts"],"comments":{"line":"//","block":["/*","*/"]},"highlight":{"keywords":["abstract","as","async","await","break","case","catch","class","const","continue","declare","default","delete","do","else","enum","export","extends","finally","for","function","if","implements","import","in","instanceof","interface","keyof","let","namespace","new","of","override","private","protected","public","readonly","return","satisfies","static","super","switch","this","throw","try","typeof","var","void","while","yield"],"constants":["true","false","null","undefined","NaN","Infinity"]},"variants":[{"id":"typescript"}],"files":[{"extensions":["ts","tsx","mts","cts"],"variant":"typescript"}]}"##,
    ),
    (
        "python",
        r##"{"name":"python","display_name":"Python","badge":"PY","aliases":["py"],"comments":{"line":"#"},"highlight":{"keywords":["and","as","assert","async","await","break","class","continue","def","del","elif","else","except","finally","for","from","global","if","import","in","is","lambda","nonlocal","not","or","pass","raise","return","try","while","with","yield"],"constants":["True","False","None"],"strings":["\"","'"]},"variants":[{"id":"python"}],"files":[{"extensions":["py","pyw","pyi"],"variant":"python"}]}"##,
    ),
    (
        "go",
        r##"{"name":"go","display_name":"Go","badge":"GO","aliases":["golang"],"comments":{"line":"//","block":["/*","*/"]},"highlight":{"keywords":["break","case","chan","const","continue","default","defer","else","fallthrough","for","func","go","goto","if","import","interface","map","package","range","return","select","struct","switch","type","var"],"constants":["true","false","nil","iota"]},"variants":[{"id":"go"}],"files":[{"extensions":["go"],"variant":"go"}]}"##,
    ),
    (
        "rust",
        r##"{"name":"rust","display_name":"Rust","badge":"RS","comments":{"line":"//","block":["/*","*/"]},"highlight":{"keywords":["as","async","await","break","const","continue","crate","dyn","else","enum","extern","fn","for","if","impl","in","let","loop","match","mod","move","mut","pub","ref","return","self","Self","static","struct","super","trait","type","unsafe","use","where","while"],"constants":["true","false"],"strings":["\""]},"variants":[{"id":"rust"}],"files":[{"extensions":["rs"],"variant":"rust"}]}"##,
    ),
    // Data and markup: comments, strings and numbers only.
    (
        "css",
        r##"{"name":"css","display_name":"CSS","badge":"CSS","comments":{"block":["/*","*/"]},"highlight":{"strings":["\"","'"]},"variants":[{"id":"css"}],"files":[{"extensions":["css"],"variant":"css"}]}"##,
    ),
    (
        "html",
        r##"{"name":"html","display_name":"HTML","badge":"HTML","aliases":["htm"],"comments":{"block":["<!--","-->"]},"highlight":{"strings":["\"","'"],"numbers":false},"variants":[{"id":"html"}],"files":[{"extensions":["html","htm","xhtml"],"variant":"html"}]}"##,
    ),
    (
        "xml",
        r##"{"name":"xml","display_name":"XML","badge":"XML","comments":{"block":["<!--","-->"]},"highlight":{"strings":["\"","'"],"numbers":false},"variants":[{"id":"xml"}],"files":[{"extensions":["xml","xsd","xsl","xslt","svg","plist"],"variant":"xml"}]}"##,
    ),
    (
        "json",
        r##"{"name":"json","display_name":"JSON","badge":"JSON","aliases":["jsonc"],"comments":{"line":"//","block":["/*","*/"]},"highlight":{"constants":["true","false","null"],"strings":["\""]},"variants":[{"id":"json"}],"files":[{"extensions":["json","jsonc","geojson","webmanifest"],"variant":"json"}]}"##,
    ),
    (
        "markdown",
        r##"{"name":"markdown","display_name":"Markdown","badge":"MD","aliases":["md"],"comments":{"block":["<!--","-->"]},"highlight":{"strings":[],"numbers":false},"variants":[{"id":"markdown"}],"files":[{"extensions":["md","markdown","mdown","mkd"],"variant":"markdown"}]}"##,
    ),
    (
        "yaml",
        r##"{"name":"yaml","display_name":"YAML","badge":"YML","aliases":["yml"],"comments":{"line":"#"},"highlight":{"strings":["\"","'"]},"variants":[{"id":"yaml"}],"files":[{"extensions":["yaml","yml"],"variant":"yaml"}]}"##,
    ),
    (
        "toml",
        r##"{"name":"toml","display_name":"TOML","badge":"TOML","comments":{"line":"#"},"highlight":{"strings":["\"","'"]},"variants":[{"id":"toml"}],"files":[{"extensions":["toml"],"names":["Cargo.lock"],"variant":"toml"}]}"##,
    ),
    (
        "ini",
        r##"{"name":"ini","display_name":"INI","badge":"INI","comments":{"line":";"},"highlight":{"strings":["\""]},"variants":[{"id":"ini"}],"files":[{"extensions":["ini","cfg"],"names":[".gitconfig",".editorconfig"],"variant":"ini"}]}"##,
    ),
    // Other common languages, coloured with the built-in word lists.
    (
        "c",
        r##"{"name":"c","display_name":"C","badge":"C","comments":{"line":"//","block":["/*","*/"]},"highlight":{"strings":["\"","'"]},"variants":[{"id":"c"}],"files":[{"extensions":["c","h"],"variant":"c"}]}"##,
    ),
    (
        "cpp",
        r##"{"name":"cpp","display_name":"C++","badge":"C++","comments":{"line":"//","block":["/*","*/"]},"highlight":{"strings":["\"","'"]},"variants":[{"id":"cpp"}],"files":[{"extensions":["cpp","cc","cxx","hpp","hh","hxx"],"variant":"cpp"}]}"##,
    ),
    (
        "csharp",
        r##"{"name":"csharp","display_name":"C#","badge":"C#","aliases":["cs"],"comments":{"line":"//","block":["/*","*/"]},"highlight":{"strings":["\"","'"]},"variants":[{"id":"csharp"}],"files":[{"extensions":["cs"],"variant":"csharp"}]}"##,
    ),
    (
        "kotlin",
        r##"{"name":"kotlin","display_name":"Kotlin","badge":"KT","aliases":["kt"],"comments":{"line":"//","block":["/*","*/"]},"highlight":{"strings":["\"","'"]},"variants":[{"id":"kotlin"}],"files":[{"extensions":["kt","kts"],"variant":"kotlin"}]}"##,
    ),
    (
        "swift",
        r##"{"name":"swift","display_name":"Swift","badge":"SWFT","comments":{"line":"//","block":["/*","*/"]},"highlight":{"strings":["\""]},"variants":[{"id":"swift"}],"files":[{"extensions":["swift"],"variant":"swift"}]}"##,
    ),
    (
        "php",
        r##"{"name":"php","display_name":"PHP","badge":"PHP","comments":{"line":"//","block":["/*","*/"]},"highlight":{"strings":["\"","'"]},"variants":[{"id":"php"}],"files":[{"extensions":["php"],"variant":"php"}]}"##,
    ),
    (
        "ruby",
        r##"{"name":"ruby","display_name":"Ruby","badge":"RB","aliases":["rb"],"comments":{"line":"#"},"highlight":{"keywords":["alias","and","begin","break","case","class","def","do","else","elsif","end","ensure","for","if","in","module","next","not","or","redo","rescue","retry","return","self","super","then","undef","unless","until","when","while","yield"],"constants":["true","false","nil"],"strings":["\"","'"]},"variants":[{"id":"ruby"}],"files":[{"extensions":["rb","rake","gemspec"],"names":["Gemfile","Rakefile"],"variant":"ruby"}]}"##,
    ),
    (
        "shell",
        r##"{"name":"shell","display_name":"Shell","badge":"SH","aliases":["sh","bash","zsh"],"comments":{"line":"#"},"highlight":{"keywords":["if","then","else","elif","fi","for","while","until","do","done","case","esac","in","function","return","break","continue","local","export","readonly","unset","select"],"constants":["true","false"],"strings":["\"","'","`"]},"variants":[{"id":"shell"}],"files":[{"extensions":["sh","bash","zsh"],"names":[".bashrc",".bash_profile",".zshrc",".profile",".zprofile"],"variant":"shell"}]}"##,
    ),
    (
        "powershell",
        r##"{"name":"powershell","display_name":"PowerShell","badge":"PS","aliases":["ps1"],"comments":{"line":"#","block":["<#","#>"]},"highlight":{"strings":["\"","'"]},"variants":[{"id":"powershell"}],"files":[{"extensions":["ps1","psm1","psd1"],"variant":"powershell"}]}"##,
    ),
    (
        "sql",
        r##"{"name":"sql","display_name":"SQL","badge":"SQL","comments":{"line":"--","block":["/*","*/"]},"highlight":{"keywords":["select","from","where","insert","into","values","update","set","delete","create","table","drop","alter","join","left","right","inner","outer","on","group","by","order","having","limit","and","or","not","as","distinct","union","SELECT","FROM","WHERE","INSERT","INTO","VALUES","UPDATE","SET","DELETE","CREATE","TABLE","DROP","ALTER","JOIN","LEFT","RIGHT","INNER","OUTER","ON","GROUP","BY","ORDER","HAVING","LIMIT","AND","OR","NOT","AS","DISTINCT","UNION"],"constants":["null","true","false","NULL","TRUE","FALSE"],"strings":["'","\""]},"variants":[{"id":"sql"}],"files":[{"extensions":["sql"],"variant":"sql"}]}"##,
    ),
    (
        "lua",
        r##"{"name":"lua","display_name":"Lua","badge":"LUA","comments":{"line":"--","block":["--[[","]]"]},"highlight":{"strings":["\"","'"]},"variants":[{"id":"lua"}],"files":[{"extensions":["lua"],"variant":"lua"}]}"##,
    ),
    (
        "dart",
        r##"{"name":"dart","display_name":"Dart","badge":"DART","comments":{"line":"//","block":["/*","*/"]},"highlight":{"strings":["\"","'"]},"variants":[{"id":"dart"}],"files":[{"extensions":["dart"],"variant":"dart"}]}"##,
    ),
    (
        "scala",
        r##"{"name":"scala","display_name":"Scala","badge":"SCLA","comments":{"line":"//","block":["/*","*/"]},"highlight":{"strings":["\"","'"]},"variants":[{"id":"scala"}],"files":[{"extensions":["scala","sc"],"variant":"scala"}]}"##,
    ),
    (
        "scss",
        r##"{"name":"scss","display_name":"SCSS","badge":"SCSS","comments":{"line":"//","block":["/*","*/"]},"highlight":{"keywords":[],"constants":[],"strings":["\"","'"]},"variants":[{"id":"scss"}],"files":[{"extensions":["scss"],"variant":"scss"}]}"##,
    ),
    (
        "less",
        r##"{"name":"less","display_name":"Less","badge":"LESS","comments":{"line":"//","block":["/*","*/"]},"highlight":{"keywords":[],"constants":[],"strings":["\"","'"]},"variants":[{"id":"less"}],"files":[{"extensions":["less"],"variant":"less"}]}"##,
    ),
    (
        "dockerfile",
        r##"{"name":"dockerfile","display_name":"Dockerfile","badge":"DKR","comments":{"line":"#"},"highlight":{"keywords":["ADD","ARG","CMD","COPY","ENTRYPOINT","ENV","EXPOSE","FROM","HEALTHCHECK","LABEL","ONBUILD","RUN","SHELL","STOPSIGNAL","USER","VOLUME","WORKDIR","AS"],"constants":[],"strings":["\"","'"]},"variants":[{"id":"dockerfile"}],"files":[{"names":["Dockerfile"],"extensions":["dockerfile"],"variant":"dockerfile"}]}"##,
    ),
    (
        "makefile",
        r##"{"name":"makefile","display_name":"Makefile","badge":"MK","comments":{"line":"#"},"highlight":{"keywords":["define","endef","else","endif","export","ifdef","ifeq","ifndef","ifneq","include","override","unexport"],"constants":[],"strings":["\"","'"]},"variants":[{"id":"makefile"}],"files":[{"names":["Makefile","GNUmakefile"],"extensions":["mk"],"variant":"makefile"}]}"##,
    ),
];

#[cfg(test)]
mod tests {
    use crate::domain::language::fallback::DESCRIPTIONS;
    use crate::domain::language::registry::Registry;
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
            ("notes.txt", "plaintext"),
            ("a.unknown", "plaintext"),
        ] {
            assert_eq!(name(path), expected, "{path}");
        }
    }
}
