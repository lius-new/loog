//! What the language's settings ask of the servers before a file is written:
//! the code actions to apply, then formatting. A server that is slow or silent
//! never keeps the file from being saved.

use std::time::{Duration, Instant};

use super::language::Question;
use super::*;
use crate::features::language_service::reply;
use crate::features::providers::Feature;
use serde_json::json;

/// How long each question may take before the file is saved anyway.
const STEP: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Actions(usize),
    Resolve(usize),
    Command(usize),
    Format,
}

pub(crate) struct SaveRun {
    file: FileId,
    pane: PaneId,
    kinds: Vec<String>,
    format: bool,
    stage: Stage,
    question: Question,
    until: Instant,
}

impl Shell {
    /// Whether saving `file` has to wait for the servers first; if it does,
    /// their work is under way.
    pub(super) fn start_save_steps(&mut self, file: FileId) -> bool {
        let Some(document) = self.workspace.core.documents.get(&file) else { return false };
        let Some(language) = self.settings.languages.get(document.meta.lang.name()) else { return false };
        let (kinds, format) = (language.code_actions_on_save.clone(), language.format_on_save);
        if kinds.is_empty() && !format {
            return false;
        }
        // Positions are asked about through a pane that shows the file.
        let shown = |pane: &PaneId| self.workspace.pane_document(*pane) == Some(file);
        let active = self.workspace.active_pane();
        let Some(pane) = Some(active).filter(shown).or_else(|| self.workspace.core.pane_ids().into_iter().find(shown)) else {
            return false;
        };
        let first = if kinds.is_empty() { Stage::Format } else { Stage::Actions(0) };
        self.ask_save_step(file, pane, kinds, format, first)
    }

    /// Asks the question of `stage`, or of the first after it that can be asked.
    fn ask_save_step(&mut self, file: FileId, pane: PaneId, kinds: Vec<String>, format: bool, mut stage: Stage) -> bool {
        loop {
            let question = match stage {
                Stage::Actions(at) => {
                    let end = self.workspace.core.documents.get(&file).map_or(0, |d| d.buffer.len());
                    let context = json!({ "context": { "triggerKind": 1, "diagnostics": [], "only": [kinds[at]] } });
                    self.question_with(Feature::CodeAction, pane, 0, |spec| spec.range(end).extra(context).timeout(STEP))
                }
                Stage::Format => {
                    let settings = self.editor_settings(pane);
                    let options = json!({ "options": { "tabSize": settings.tab_width, "insertSpaces": !settings.use_tabs } });
                    self.question_with(Feature::Formatting, pane, 0, |spec| spec.extra(options).timeout(STEP))
                }
                Stage::Resolve(_) | Stage::Command(_) => None,
            };
            if let Some(question) = question {
                let until = Instant::now() + STEP;
                self.save_runs.push(SaveRun { file, pane, kinds, format, stage, question, until });
                return true;
            }
            match stage {
                Stage::Actions(at) if at + 1 < kinds.len() => stage = Stage::Actions(at + 1),
                Stage::Actions(_) if format => stage = Stage::Format,
                _ => return false,
            }
        }
    }

    pub(super) fn save_steps_waiting(&self) -> bool {
        !self.save_runs.is_empty()
    }

    pub(super) fn poll_save_steps(&mut self) -> bool {
        let mut changed = false;
        for run in std::mem::take(&mut self.save_runs) {
            let progress = run.question.handle.poll();
            let late = Instant::now() >= run.until;
            if !progress.finished && !late {
                self.save_runs.push(run);
                continue;
            }
            changed = true;
            let current = progress.finished && self.still(&run.question).is_some();
            let SaveRun { file, pane, kinds, format, stage, question, .. } = run;
            // The step after this one.
            let next = match stage {
                Stage::Actions(at) | Stage::Resolve(at) | Stage::Command(at) if at + 1 < kinds.len() => Some(Stage::Actions(at + 1)),
                Stage::Actions(_) | Stage::Resolve(_) | Stage::Command(_) => format.then_some(Stage::Format),
                Stage::Format => None,
            };
            // A question of its own the step still has: resolving an action or
            // running its command.
            let mut more = None;
            match stage {
                Stage::Actions(at) if current => {
                    let kind = kinds[at].clone();
                    let mut actions: Vec<_> = progress
                        .usable(Feature::CodeAction)
                        .iter()
                        .flat_map(|part| {
                            reply::code_actions(&part.value, part.encoding).into_iter().map(|action| (part.instance, action))
                        })
                        .filter(|(_, action)| {
                            action.disabled.is_none()
                                && action.kind.as_ref().is_some_and(|k| *k == kind || k.starts_with(&format!("{kind}.")))
                        })
                        .collect();
                    actions.sort_by_key(|(_, action)| !action.preferred);
                    if let Some((source, action)) = actions.into_iter().next() {
                        if action.needs_resolve {
                            let resolve = self.question_with(Feature::CodeActionResolve, pane, 0, |spec| {
                                spec.extra(action.raw.clone()).target(source).timeout(STEP)
                            });
                            more = resolve.map(|question| (Stage::Resolve(at), question));
                        } else {
                            more = self.apply_on_save(pane, at, source, action);
                        }
                    }
                }
                Stage::Resolve(at) if current => {
                    let found = progress.usable(Feature::CodeActionResolve).first().and_then(|part| {
                        reply::code_actions(&json!([part.value.clone()]), part.encoding)
                            .into_iter()
                            .find(|action| action.disabled.is_none())
                            .map(|action| (part.instance, action))
                    });
                    if let Some((source, action)) = found {
                        more = self.apply_on_save(pane, at, source, action);
                    }
                }
                Stage::Format if current => {
                    let parts = progress.usable(Feature::Formatting);
                    if parts.iter().any(|part| part.value.as_array().is_some_and(|edits| !edits.is_empty())) {
                        self.apply_formatting(&question, &parts);
                    }
                }
                _ => {}
            }
            if let Some((stage, question)) = more {
                let until = Instant::now() + STEP;
                self.save_runs.push(SaveRun { file, pane, kinds, format, stage, question, until });
                continue;
            }
            if next.is_some_and(|next| self.ask_save_step(file, pane, kinds, format, next)) {
                continue;
            }
            self.save_prepared(file);
        }
        changed
    }

    /// Makes an action's changes, and returns the question that runs its
    /// command, if it has one.
    fn apply_on_save(&mut self, pane: PaneId, at: usize, source: u64, action: reply::CodeAction) -> Option<(Stage, Question)> {
        if let Some(edit) = action.edit {
            if let Err(error) = self.apply_changes(edit, &[]) {
                self.tell(crate::domain::notification_center::Severity::Error, error);
                return None;
            }
        }
        let command = action.command?;
        let extra = json!({ "command": command.command, "arguments": command.arguments });
        self.question_with(Feature::ExecuteCommand, pane, 0, |spec| spec.extra(extra).target(source).timeout(STEP))
            .map(|question| (Stage::Command(at), question))
    }
}
