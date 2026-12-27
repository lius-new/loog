//! Changes to files that a server or an extension asks for.

use crate::app::context::AppContext;
use crate::app::state::{AppState, Area};
use crate::domain::document::DocumentStamp;
use crate::features::language_service::reply::WorkspaceEdit;

#[derive(Clone)]
pub(crate) struct Request {
    pub(crate) edit: WorkspaceEdit,
    /// The documents that were open when the question was asked, with their state.
    pub(crate) stamps: Vec<(loog_workspace_api::ResourceRef, DocumentStamp)>,
    pub(crate) rect: Area,
    /// What the edit was for, for messages ("Rename", "Quick fix").
    pub(crate) title: String,
    /// Who waits to hear whether the edit was made.
    pub(crate) reply: Option<Reply>,
}

#[derive(Clone)]
pub(crate) enum Reply {
    Native(std::sync::Arc<dyn Fn(Result<usize, String>) + Send + Sync>),
}

/// The stamps of every open text document now.
pub(crate) fn stamps(app: &AppState) -> Vec<(loog_workspace_api::ResourceRef, DocumentStamp)> {
    app.workspace
        .documents
        .iter()
        .filter(|(_, d)| d.is_text())
        .map(|(id, d)| (d.meta.resource.clone(), d.stamp(*id)))
        .collect()
}

/// Hands the edit to the window, which holds the documents.
pub(crate) fn apply(context: &AppContext, request: Request) {
    context.update(|app| app.edits.push(request));
}
