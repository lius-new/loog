use super::*;

/// Run after building the official language-server extensions (`loog-language-servers`,
/// `loog-lsp-rust-analyzer`) and installing them into a folder named by
/// `LOOG_MIGRATION_PACKAGES`.
/// This uses the real executor, owner grants/trust, frame transport, WASM SDK and
/// native result conversion. Slow component compilation is excluded from warmed
/// request measurements and retained in a persistent local cache.
#[test]
#[ignore = "requires locally built official plugins and real language servers"]
fn official_language_components_reach_native_consumers_without_host_servers() {
    use crate::features::language_service::request::Feature;
    use std::time::Instant;
    let packages = std::env::var_os("LOOG_MIGRATION_PACKAGES")
        .map(std::path::PathBuf::from)
        .expect(
            "set LOOG_MIGRATION_PACKAGES to the folder the official extensions are installed in",
        );
    let installed = crate::infrastructure::extensions::state::read(&packages);
    let package_dir = |id: &str| {
        let entry = installed
            .extensions
            .get(id)
            .expect("run the local staging script first");
        crate::infrastructure::extensions::state::version_dir(&packages, id, &entry.version)
    };
    let fixture_bytes: usize = std::env::var("LOOG_MIGRATION_BYTES")
        .ok()
        .map(|value| value.parse().unwrap())
        .unwrap_or(0);
    assert!([0, 1024 * 1024, 8 * 1024 * 1024].contains(&fixture_bytes));
    let mut exceeded = Vec::new();
    let mut cases = vec![
        (
            "rust",
            "loog.lsp.rust-analyzer",
            "src/main.rs",
            "Cargo.toml",
            "[workspace]\n[package]\nname=\"loog_native\"\nversion=\"0.1.0\"\nedition=\"2021\"\n",
            "struct Counter;\nfn add(a: i32, b: i32) -> i32 { a + b }\nfn main() { let value = add(1, 2); println!(\"{}\", value); }\n",
        ),
        (
            "go",
            "loog.lsp.gopls",
            "main.go",
            "go.mod",
            "module example.com/loognative\n\ngo 1.26\n",
            "package main\nimport \"fmt\"\ntype Counter struct{}\nfunc add(a int, b int) int { return a+b }\nfunc main() { value := add(1,2); fmt.Println(value) }\n",
        ),
        (
            "javascript",
            "loog.lsp.typescript-language-server",
            "main.js",
            "jsconfig.json",
            "{\"compilerOptions\":{\"checkJs\":true,\"target\":\"ES2022\"}}",
            "class Counter {}\n/** @param {number} a @param {number} b */\nfunction add(a, b) { return a+b; }\nconst value = add(1,2);\nconsole.log(value);\n",
        ),
        (
            "typescript",
            "loog.lsp.typescript-language-server",
            "main.ts",
            "tsconfig.json",
            "{\"compilerOptions\":{\"strict\":true,\"target\":\"ES2022\"}}",
            "class Counter {}\nfunction add(a: number, b: number): number { return a+b; }\nconst value = add(1,2);\nconsole.log(value);\n",
        ),
    ];
    if std::env::var_os("LOOG_MIGRATION_VARIANTS").is_some() {
        cases.extend([
            ("jsx", "loog.lsp.typescript-language-server", "main.jsx", "jsconfig.json",
             r#"{"compilerOptions":{"checkJs":true,"jsx":"preserve","target":"ES2022"}}"#,
             "// @ts-nocheck\nclass Counter {}\n/** @param {number} a @param {number} b */\nfunction add(a, b) { return a+b; }\nconst view = <div/>;\nconst value = add(1,2); console.log(value);\n"),
            ("tsx", "loog.lsp.typescript-language-server", "main.tsx", "tsconfig.json",
             r#"{"compilerOptions":{"strict":true,"jsx":"preserve","target":"ES2022"}}"#,
             "declare namespace JSX { interface IntrinsicElements { div: {} } }\nclass Counter {}\nfunction add(a:number,b:number):number { return a+b; }\nconst view = <div/>;\nconst value = add(1,2); console.log(value);\n"),
        ]);
    }
    for (language, extension, filename, marker, project, text) in cases {
        let base_language = match language {
            "jsx" => "javascript",
            "tsx" => "typescript",
            other => other,
        };
        if std::env::var("LOOG_MIGRATION_LANGUAGE")
            .ok()
            .is_some_and(|name| name != language)
        {
            continue;
        }
        let mut content = text.to_owned();
        if fixture_bytes > 0 {
            content.push_str("/*");
            let padding = "中😀\r\n";
            content.push_str(&padding.repeat((fixture_bytes - content.len() - 2) / padding.len()));
            content.push_str(&"x".repeat(fixture_bytes - content.len() - 2));
            content.push_str("*/");
            assert_eq!(content.len(), fixture_bytes);
        }
        let text = content.as_str();
        let package = package_dir(extension);
        assert!(
            package.join("extension.wasm").is_file(),
            "build/stage {extension} first"
        );
        let root = repo()
            .join("target/language-migration/projects")
            .join(if fixture_bytes == 0 {
                language.to_owned()
            } else {
                format!("{language}-{fixture_bytes}")
            });
        let _ = std::fs::remove_file(root.join("native-observed.json"));
        let path = root.join(filename);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(root.join(marker), project).unwrap();
        std::fs::write(&path, text).unwrap();
        let mut f = fixture_package(
            &format!("official-{language}"),
            text,
            0..0,
            &package,
            Some(
                std::env::var_os("LOOG_MIGRATION_CACHE")
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| repo().join("target/language-migration/cache")),
            ),
        );
        f.app.workspace = AppState::new().workspace;
        f.path = path.clone();
        f.app.workspace.open_path(path.clone(), text.into());
        assert_eq!(
            f.app.workspace.documents[&f.app.workspace.active_document().unwrap()]
                .meta
                .lang
                .definition()
                .name
                .as_ref(),
            base_language,
            "acceptance metadata must recognize {filename}"
        );
        f.app.explorer.model.add_root(
            &crate::infrastructure::explorer_filesystem::ExplorerFilesystem,
            root.clone(),
        );
        let trust = std::sync::Arc::new(
            crate::infrastructure::extensions::trust_store::TrustStore::default(),
        );
        trust.set_workspace(std::slice::from_ref(&root));
        trust.trust(&root).unwrap();
        f.service.set_trust(trust);
        f.service.set_clock(|| 0);
        let effects = f.service.set_setting_sources(
            serde_json::json!({format!("{extension}.performance"): true}),
            None,
            false,
        );
        f.apply(effects);
        if extension.ends_with("typescript-language-server") {
            f.service
                .load_package(&package_dir("loog.runtime.node"))
                .unwrap();
        }
        eprintln!("official {language}: loading component and starting server");
        let pre_activation_memory = migration_metrics::snapshot();
        let startup_started = Instant::now();
        f.observe();
        let ready = format!("{extension}.completion");
        f.pump_until(|f| {
            let package = f.service.package(extension).unwrap();
            package.lifecycle.state() == State::Failed
                || package.logs.iter().any(|(level, _)| *level >= 2)
                || package
                    .provider_configurations
                    .get(&ready)
                    .is_some_and(|configuration| configuration.enabled)
        });
        assert_eq!(
            f.service.package(extension).unwrap().lifecycle.state(),
            State::Active,
            "{:?}",
            f.service.package(extension).unwrap().logs
        );
        assert!(
            f.service
                .package(extension)
                .unwrap()
                .provider_configurations
                .get(&ready)
                .is_some_and(|configuration| configuration.enabled),
            "{language}: server failed to initialize: {:?}",
            f.service.package(extension).unwrap().logs
        );
        let initial_code_source = f.service.package(extension).unwrap().code_source;
        if std::env::var_os("LOOG_MIGRATION_REQUIRE_AOT").is_some() {
            assert_eq!(
                initial_code_source,
                Some(loog_extension_host::CodeSource::PublishedAot),
                "AOT must load without compiling"
            );
        }
        let initialized_ms = startup_started.elapsed().as_secs_f64() * 1000.0;
        let mut first_usable_ms = None;
        let cursor = text.rfind("add(").unwrap() + 1;
        let mut token = 1000;
        let mut peak_memory = migration_metrics::snapshot();
        let mut ask = |f: &mut Fixture, feature, extra: serde_json::Value| {
            token += 1;
            let file = f.app.workspace.active_document().unwrap();
            let document = &f.app.workspace.documents[&file];
            let ask = LanguageAsk {
                feature,
                resource: path.clone().into(),
                stamp: Stamp {
                    incarnation: document.incarnation,
                    version: document.buffer.version(),
                },
                start: extra
                    .get("_offset")
                    .and_then(serde_json::Value::as_u64)
                    .map_or(cursor, |n| n as usize),
                end: cursor,
                extra,
                target: None,
                server: None,
                timeout: Some(Duration::from_secs(5)),
            };
            let mut effects = Vec::new();
            assert_eq!(
                f.service
                    .request_language(&f.app, &ask, token, &mut effects),
                1,
                "{language}: {feature:?}; state: {:?}; error: {:?}; logs: {:?}",
                f.service.package(extension).unwrap().lifecycle.state(),
                f.service.package(extension).unwrap().last_error,
                f.service.package(extension).unwrap().logs
            );
            let started = Instant::now();
            f.apply(effects);
            f.pump_until(|f| f.language.iter().any(|(asked, _)| *asked == token));
            let at = f
                .language
                .iter()
                .position(|(asked, _)| *asked == token)
                .unwrap();
            let answer = f
                .language
                .remove(at)
                .1
                .map(|answer| answer.value)
                .unwrap_or(serde_json::Value::Null);
            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
            migration_metrics::sample(&mut peak_memory);
            (answer, elapsed)
        };
        // Indexing may still be active after initialize. Warm-up has its own
        // deadline and is never silently counted as a successful request sample.
        let indexing = Instant::now() + Duration::from_secs(60);
        let mut warm_attempts = 0;
        let warm_started = Instant::now();
        let mut stable_probes = 0;
        loop {
            warm_attempts += 1;
            let (completion, _) = ask(
                &mut f,
                Feature::Completion,
                serde_json::json!({"context":{"triggerKind":1}}),
            );
            let has_completion = completion
                .get("items")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|items| !items.is_empty())
                || completion.as_array().is_some_and(|items| !items.is_empty());
            let mut usable = false;
            if has_completion {
                let (hover, _) = ask(&mut f, Feature::Hover, serde_json::Value::Null);
                let (definition, _) = ask(&mut f, Feature::Definition, serde_json::Value::Null);
                if !hover.is_null() && definition.as_array().is_some_and(|items| !items.is_empty())
                {
                    usable = true;
                }
            }
            if usable && first_usable_ms.is_none() {
                first_usable_ms = Some(startup_started.elapsed().as_secs_f64() * 1000.0);
            }
            stable_probes = if usable { stable_probes + 1 } else { 0 };
            if stable_probes >= 10 && warm_started.elapsed() >= Duration::from_secs(2) {
                break;
            }
            assert!(
                Instant::now() < indexing,
                "{language}: indexing produced no completions"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("official {language}: ready after {warm_attempts} indexing probes");
        let idle_memory = migration_metrics::snapshot();
        let (hover, _) = ask(&mut f, Feature::Hover, serde_json::Value::Null);
        assert!(!hover.is_null(), "{language}: hover");
        let (definition, _) = ask(&mut f, Feature::Definition, serde_json::Value::Null);
        assert!(
            !definition.as_array().unwrap().is_empty(),
            "{language}: definition"
        );
        let (rename, _) = ask(
            &mut f,
            Feature::Rename,
            serde_json::json!({"newName":"sum"}),
        );
        assert!(
            rename.get("documentChanges").is_some() || rename.get("changes").is_some(),
            "{language}: rename"
        );
        let mut functional_checks = Vec::new();
        if std::env::var_os("LOOG_MIGRATION_FULL_CHECKS").is_some() {
            for feature in [
                Feature::DocumentSymbol,
                Feature::References,
                Feature::DocumentHighlight,
                Feature::PrepareRename,
                Feature::FoldingRange,
                Feature::SelectionRange,
                Feature::Formatting,
                Feature::RangeFormatting,
                Feature::OnTypeFormatting,
                Feature::InlayHint,
                Feature::CodeAction,
                Feature::CodeLens,
                Feature::PrepareCallHierarchy,
                Feature::PrepareTypeHierarchy,
                Feature::TypeDefinition,
                Feature::Implementation,
                Feature::WorkspaceSymbol,
                Feature::SignatureHelp,
            ] {
                if f.service
                    .matching_language_providers(feature, base_language, None, None)
                    .is_empty()
                {
                    continue;
                }
                let extra = if feature == Feature::SignatureHelp {
                    serde_json::json!({"_offset":text.rfind("add(").unwrap()+4})
                } else if matches!(
                    feature,
                    Feature::PrepareTypeHierarchy
                        | Feature::TypeDefinition
                        | Feature::Implementation
                ) {
                    serde_json::json!({"_offset":text.find("Counter").unwrap()+1})
                } else if feature == Feature::OnTypeFormatting {
                    serde_json::json!({"_offset":text.rfind(';').map_or(cursor, |i| i+1),"ch":";"})
                } else if feature == Feature::WorkspaceSymbol {
                    serde_json::json!({"query":"add"})
                } else {
                    serde_json::Value::Null
                };
                let (answer, _) = ask(&mut f, feature, extra);
                assert!(
                    !answer.is_null(),
                    "{language}: functional {feature:?}; logs: {:?}",
                    f.service.package(extension).unwrap().logs
                );
                functional_checks.push(format!("{feature:?}"));
                let resolve = match feature {
                    Feature::CodeAction => Some(Feature::CodeActionResolve),
                    Feature::CodeLens => Some(Feature::CodeLensResolve),
                    _ => None,
                };
                if let Some(resolve) = resolve
                    && !f
                        .service
                        .matching_language_providers(resolve, base_language, None, None)
                        .is_empty()
                    && let Some(item) = answer.as_array().and_then(|items| items.first())
                {
                    let (resolved, _) =
                        ask(&mut f, resolve, serde_json::json!({"data":item["data"]}));
                    assert!(
                        resolved.is_object(),
                        "{language}: {resolve:?}: {resolved:?}"
                    );
                    functional_checks.push(format!("{resolve:?}"));
                }
                if matches!(
                    feature,
                    Feature::PrepareCallHierarchy | Feature::PrepareTypeHierarchy
                ) && let Some(item) = answer.as_array().and_then(|items| items.first())
                {
                    let nested = if feature == Feature::PrepareCallHierarchy {
                        vec![Feature::IncomingCalls, Feature::OutgoingCalls]
                    } else {
                        vec![Feature::Supertypes, Feature::Subtypes]
                    };
                    for nested in nested {
                        let (reply, _) =
                            ask(&mut f, nested, serde_json::json!({"data":item["data"]}));
                        assert!(reply.is_array(), "{language}: functional {nested:?}");
                        functional_checks.push(format!("{nested:?}"));
                    }
                }
            }
            let (completion, _) = ask(&mut f, Feature::Completion, serde_json::Value::Null);
            if f.service
                .package(extension)
                .unwrap()
                .provider_configurations
                .get(&format!("{extension}.completion"))
                .is_some_and(|c| c.resolve)
            {
                let item = completion["items"]
                    .as_array()
                    .and_then(|items| items.first())
                    .unwrap()
                    .clone();
                let (resolved, _) = ask(&mut f, Feature::CompletionResolve, item);
                assert!(
                    resolved["label"].is_string(),
                    "{language}: completion resolve"
                );
                functional_checks.push("CompletionResolve".to_owned());
            }
        }
        let mut timings = serde_json::Map::new();
        for feature in [Feature::Completion, Feature::Hover, Feature::Definition] {
            for _ in 0..10 {
                ask(&mut f, feature, serde_json::Value::Null);
            }
            let mut samples = Vec::new();
            for _ in 0..100 {
                let (answer, elapsed) = ask(&mut f, feature, serde_json::Value::Null);
                assert!(
                    !answer.is_null(),
                    "{language}: measured request failed at sample {}: {feature:?}; state: {:?}; error: {:?}; logs: {:?}; trace: {:?}",
                    samples.len(),
                    f.service.package(extension).unwrap().lifecycle.state(),
                    f.service.package(extension).unwrap().last_error,
                    f.service.package(extension).unwrap().logs,
                    f.trace
                );
                samples.push(elapsed);
            }
            samples.sort_by(f64::total_cmp);
            timings.insert(format!("{feature:?}"), serde_json::json!({"count":samples.len(),"p50_ms":samples[49],"p95_ms":samples[94],"samples_ms":samples}));
        }
        let cpu: Vec<_> = f
            .service
            .package(extension)
            .unwrap()
            .logs
            .iter()
            .filter_map(|(_, text)| {
                text.strip_prefix("language-metrics ")
                    .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
            })
            .collect();
        let restart_started = Instant::now();
        let old_process = *f.service.processes.keys().next().unwrap();
        f.processes.kill(old_process);
        f.pump_until(|f| {
            !f.service.processes.is_empty()
                && !f.service.processes.contains_key(&old_process)
                && f.service
                    .package(extension)
                    .unwrap()
                    .provider_configurations
                    .get(&ready)
                    .is_some_and(|c| c.enabled)
        });
        loop {
            if !ask(&mut f, Feature::Hover, serde_json::Value::Null)
                .0
                .is_null()
            {
                break;
            }
            assert!(
                restart_started.elapsed() < Duration::from_secs(30),
                "{language}: restart failed"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        let restart_ms = restart_started.elapsed().as_secs_f64() * 1000.0;
        let stop_started = Instant::now();
        let effects = f.service.stop(extension);
        f.apply(effects);
        let stopped = Instant::now() + Duration::from_secs(5);
        while !f.service.processes.is_empty() && Instant::now() < stopped {
            while let Ok(event) = f.process_events.try_recv() {
                let effects = f.service.handle_process_event(event);
                f.apply(effects);
            }
            while let Ok(event) = f.events.try_recv() {
                let effects = f.service.handle_event(&mut f.app, event);
                f.apply(effects);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            f.service.processes.is_empty(),
            "{language}: processes reclaimed"
        );
        std::fs::write(root.join("native-observed.json"), serde_json::to_vec_pretty(&serde_json::json!({"code_source":initial_code_source,"language":language,"document_bytes":text.len(),"route":"native-executor-wasm-provider-consumer","indexing_probes":warm_attempts,"initialized_ms":initialized_ms,"first_usable_ms":first_usable_ms,"pre_activation_memory":pre_activation_memory,"profile":if cfg!(debug_assertions){"debug"}else{"release"},"small_document":timings,"functional_checks":functional_checks,"guest_cpu":cpu,"idle_memory":idle_memory,"observed_peak_memory":peak_memory,"restart_ms":restart_ms,"exit_ms":stop_started.elapsed().as_secs_f64()*1000.0})).unwrap()).unwrap();
        if std::env::var_os("LOOG_MIGRATION_COMPARE").is_some() {
            let baseline: serde_json::Value = serde_json::from_slice(
                &std::fs::read(root.join("baseline-observed.json"))
                    .expect("collect the matching original-host baseline first"),
            )
            .unwrap();
            for operation in ["Completion", "Hover", "Definition"] {
                let reference = baseline["small_document"][operation]["p95_ms"]
                    .as_f64()
                    .unwrap();
                let measured = timings[operation]["p95_ms"].as_f64().unwrap();
                let budget = reference + 10.0f64.max(reference * 0.2);
                if measured > budget {
                    exceeded.push(format!(
                        "{language} {operation}: {measured:.3} ms > {budget:.3} ms"
                    ));
                }
            }
        }
    }
    assert!(
        exceeded.is_empty(),
        "performance budgets exceeded: {exceeded:?}"
    );
}
