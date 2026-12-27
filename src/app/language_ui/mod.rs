//! Where answers of extensions and servers that concern the editor arrive.
//! What the window can show of them is kept on the state; the rest says that it
//! is not built yet.

use super::context::AppContext;

pub(crate) mod completion;
pub(crate) mod edit;
pub(crate) mod navigate;
pub(crate) mod resource_edits;

/// Lets what waited on the extensions go on.
pub(crate) fn tick(_context: &AppContext) {}
