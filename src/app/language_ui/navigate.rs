//! Going to a place a server or an extension names.

use crate::app::context::AppContext;
use crate::app::state::Area;
use crate::features::language_service::reply::Span;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub(crate) struct Place {
    pub(crate) path: PathBuf,
    pub(crate) span: Span,
}

impl Place {
    pub(crate) fn span(path: PathBuf, span: Span) -> Self {
        Place { path, span }
    }
}

pub(crate) fn go(context: &AppContext, place: Place, _rect: Area, _remember: bool) {
    context.update(|app| app.jumps.push(place));
}
