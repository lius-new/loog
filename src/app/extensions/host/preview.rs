//! File previews rendered by extensions.
use super::*;

impl ExtensionHost {
    pub(crate) fn file_preview(
        &self,
        path: &Path,
        owner: Option<&crate::domain::preview::Owner>,
    ) -> Option<
        Result<
            (
                crate::domain::preview::Owner,
                crate::infrastructure::extensions::preview::Renderer,
            ),
            String,
        >,
    > {
        let suffix = path.extension()?.to_str()?.to_ascii_lowercase();
        let service = self.inner.service.lock().unwrap();
        let (package, preview) = service
            .contributing_packages()
            .filter(|package| {
                !package.disabled && package.lifecycle.state() != super::super::State::Failed
            })
            .filter(|package| {
                owner.is_none_or(|owner| {
                    package.manifest.id == owner.id && package.identity.digest == owner.digest
                })
            })
            .filter_map(|package| {
                package
                    .manifest
                    .contributes
                    .previews
                    .iter()
                    .find(|preview| preview.extensions.contains(&suffix))
                    .map(|preview| (package, preview))
            })
            .min_by(|(a, _), (b, _)| a.manifest.id.cmp(&b.manifest.id))?;
        let owner = crate::domain::preview::Owner {
            id: package.manifest.id.clone(),
            digest: package.identity.digest.clone(),
        };
        Some(
            service
                .plan_user_tool(&package.manifest.id, &preview.program, &preview.args)
                .map(|tool| {
                    (
                        owner,
                        crate::infrastructure::extensions::preview::Renderer {
                            tool,
                            protocol: preview.protocol,
                            deeplinks: preview.deeplinks,
                            theme: preview.theme,
                        },
                    )
                })
                .map_err(|error| error.to_string()),
        )
    }

    /// Whether an extension that is installed and enabled previews this file, and what that
    /// preview is called (`Some(None)` when its manifest gives no name). It follows the
    /// extension: once the extension is disabled or removed there is no answer.
    pub(crate) fn preview_label(&self, path: &Path) -> Option<Option<String>> {
        let suffix = path.extension()?.to_str()?.to_ascii_lowercase();
        let service = self.inner.service.lock().unwrap();
        // The same extension is chosen as in `file_preview`.
        service
            .contributing_packages()
            .filter(|package| {
                !package.disabled && package.lifecycle.state() != super::super::State::Failed
            })
            .filter_map(|package| {
                package
                    .manifest
                    .contributes
                    .previews
                    .iter()
                    .find(|preview| preview.extensions.contains(&suffix))
                    .map(|preview| (package.manifest.id.clone(), preview.label.clone()))
            })
            .min_by(|(a, _), (b, _)| a.cmp(b))
            .map(|(_, label)| label)
    }

    pub(crate) fn frame(&self) -> crate::ui::extensions_binding::Frame {
        let mut frame =
            crate::app::extensions_view::installed_frame(&self.inner.service.lock().unwrap());
        self.add_registry(&mut frame);
        self.add_management(&mut frame);
        frame
    }

    pub(crate) fn needs_attention(&self) -> bool {
        self.inner
            .service
            .lock()
            .unwrap()
            .packages()
            .any(|package| package.lifecycle.state() == super::super::State::Failed)
    }
}
