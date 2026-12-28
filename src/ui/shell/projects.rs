//! Each workspace folder's `.loog/settings.json`: read when the folders change
//! and when it is saved here, and laid over the user's settings for what lies
//! in that folder.

use super::*;
use crate::domain::notification_center::Severity;
use crate::features::localization::tr_with;
use crate::features::terminal::ShellKind;
use crate::domain::language::{AssociationSpec, LanguageRules, Registry, PATH_CASE_INSENSITIVE};
use crate::features::settings::rules::FileAssociation;
use crate::infrastructure::project_settings::{self, ProjectSettings};

/// The settings of the innermost folder of `projects` that holds `path`.
pub(super) fn project_of<'a>(projects: &'a [(PathBuf, ProjectSettings)], path: &Path) -> Option<&'a ProjectSettings> {
    projects
        .iter()
        .filter(|(root, _)| path.starts_with(root))
        .max_by_key(|(root, _)| root.components().count())
        .map(|(_, project)| project)
}

fn specs(associations: &[FileAssociation]) -> Vec<AssociationSpec<'_>> {
    associations.iter().map(FileAssociation::spec).collect()
}

impl Shell {
    /// Reads the projects again when the folders of the workspace changed.
    pub(super) fn follow_projects(&mut self) {
        if self.project_roots != self.explorer.roots() {
            self.read_projects();
        }
    }

    /// Reads every folder's project settings and applies them with the user's:
    /// which language a file is in, and how its document is edited. Problems
    /// that are new since the last read are told.
    pub(super) fn read_projects(&mut self) {
        self.project_roots = self.explorer.roots().to_vec();
        let mut fresh = Vec::new();
        for root in &self.project_roots {
            let project = match project_settings::read(root) {
                Ok(Some(project)) => project,
                Ok(None) => continue,
                Err(error) => ProjectSettings {
                    errors: vec![format!("not applied: {error}")],
                    ..Default::default()
                },
            };
            fresh.push((root.clone(), project));
        }
        let mut problems = Vec::new();
        for (root, project) in &fresh {
            let known = self.projects.iter().any(|(of, one)| of == root && one == project);
            if let Some(first) = project.errors.first().filter(|_| !known) {
                let more = match project.errors.len() {
                    1 => String::new(),
                    count => format!(" (and {} more)", count - 1),
                };
                problems.push(format!("{}: {first}{more}", project_settings::path(root).display()));
            }
        }
        self.projects = fresh;
        for problem in problems {
            self.tell(Severity::Warning, problem);
        }

        let named: Vec<(PathBuf, Vec<FileAssociation>)> = self
            .projects
            .iter()
            .map(|(root, project)| {
                let associations = project
                    .overrides
                    .get("file_associations")
                    .and_then(|value| serde_json::from_value(value.clone()).ok())
                    .unwrap_or_default();
                (root.clone(), associations)
            })
            .collect();
        let projects: Vec<_> = named.iter().map(|(root, associations)| (root.clone(), specs(associations))).collect();
        let registry = Registry::builtin();
        // Associations whose language is unavailable are skipped until it returns.
        let (rules, _) = LanguageRules::compile(
            &registry,
            PATH_CASE_INSENSITIVE,
            &self.project_roots,
            &specs(&self.settings.file_associations),
            &projects,
        );
        self.workspace.set_language_rules(registry, std::sync::Arc::new(rules));
        self.configured.clear();
        self.configure_documents();
    }

    /// The shell the project holding `folder` asks its terminals to start.
    pub(super) fn project_shell(&self, folder: &Path) -> Option<ShellKind> {
        let value = project_of(&self.projects, folder)?.overrides.get("default_shell")?;
        serde_json::from_value(value.clone()).ok()
    }

    /// Opens the settings file of the project in front, making it first if
    /// there is none.
    pub(super) fn open_project_settings(&mut self) {
        let roots = self.explorer.roots();
        let held = self
            .workspace
            .active_meta()
            .and_then(|meta| meta.local_path())
            .and_then(|path| roots.iter().filter(|root| path.starts_with(root)).max_by_key(|root| root.components().count()));
        let Some(root) = held.or_else(|| roots.first()).cloned() else {
            return self.tell(Severity::Error, tr("Open a folder to add project settings."));
        };
        match project_settings::ensure(&root) {
            Ok(path) => self.open_config(Some(path)),
            Err(error) => self.tell(Severity::Error, tr_with("Could not open project settings: {error}", &[("error", &error.to_string())])),
        }
    }
}
