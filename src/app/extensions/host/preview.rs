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
}
