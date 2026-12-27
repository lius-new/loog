//! Replacing what a search of the folder found, in every file.

use super::*;
use crate::features::search::{replace, FileMatches, Matcher};
use crate::infrastructure::document_filesystem as disk;
use loog_editor_core::text::EditKind;
use std::sync::Arc;

impl Shell {
    pub(super) fn ask_replace_everywhere(&mut self) {
        let results = &self.search.results;
        if !results.complete || results.matches == 0 {
            self.message = Some("先等搜索完成".into());
            return;
        }
        let mut message = format!(
            "将替换 {} 个文件中的 {} 处。",
            results.files.len(),
            results.matches
        );
        if results.limit_hit {
            message.push_str("结果只列出了一部分，没有列出的不会被替换。");
        }
        message.push_str("没有打开的文件会直接写入磁盘。");
        self.dialog = Some(Dialog {
            title: "全部替换？".into(),
            message,
            buttons: vec![("替换", Command::ReplaceEverywhere), ("取消", Command::Dismiss)],
            selected: 1,
        });
    }

    pub(super) fn replace_everywhere(&mut self) {
        let spec = self.search.options.spec(self.search.query.text());
        let matcher = match Matcher::new(&spec) {
            Ok(matcher) => matcher,
            Err(error) => {
                self.message = Some(error);
                return;
            }
        };
        let template = self.search.replacement.text().to_owned();
        let files = self.search.results.files.clone();
        let (mut done, mut failed) = (0, Vec::new());
        for file in files {
            match self.replace_in(&matcher, &file, &template) {
                Ok(()) => done += 1,
                Err(error) => failed.push(format!("{}：{error}", file.name())),
            }
        }
        self.message = Some(match failed.first() {
            None => format!("已在 {done} 个文件中替换"),
            Some(first) => format!("替换了 {done} 个文件，{} 个失败（{first}）", failed.len()),
        });
        self.run_search();
    }

    /// An open file is edited and left unsaved; any other is rewritten in the
    /// encoding it has.
    fn replace_in(
        &mut self,
        matcher: &Matcher,
        file: &Arc<FileMatches>,
        template: &str,
    ) -> Result<(), String> {
        let path = file.path.local_path().ok_or("不是本地文件")?.to_path_buf();
        let open = self.workspace.file_id_for_path(&path);
        if let Some(id) = open.filter(|id| self.workspace.open_error(*id).is_none()) {
            let document = self.workspace.core.documents.get(&id).ok_or("文件已关闭")?;
            if document.meta.read_only {
                return Err("只读".into());
            }
            let changes = replace::plan(matcher, document.buffer.text(), file, None, template)?;
            let mut editor = self.workspace.document_editor_mut(id).ok_or("无法编辑")?;
            editor.begin_transaction(u64::MAX);
            // From the end, so that the ranges before stay where they are.
            for (range, new) in changes.into_iter().rev() {
                editor.replace(range, &new, EditKind::Other).map_err(|e| e.to_string())?;
            }
            editor.end_transaction();
            return Ok(());
        }
        let (decoded, _) = disk::read_encoded(&path, None, disk::MAX_EDITABLE_FILE_BYTES)
            .map_err(|e| e.to_string())?;
        let changes = replace::plan(matcher, &decoded.text, file, None, template)?;
        let new = replace::apply(&decoded.text, &changes);
        disk::write_encoded(&path, &new, decoded.format).map_err(|e| e.to_string())
    }
}
