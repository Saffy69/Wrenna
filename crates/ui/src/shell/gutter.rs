//! A diff against the tracked revision, or the last save outside Git.
//! Native decorations follow wrapping, folding, edits and selection changes.
use super::*;
use gpui_component::input::{GutterDecoration, GutterDecorationCollection};
use similar::{DiffTag, TextDiff};
use std::{io::Read, path::Path, process::Stdio};

const LIMIT: usize = 1024 * 1024;
const LINE_LIMIT: usize = 50_000;

#[derive(Default)]
pub(super) struct Gutter {
    collection: GutterDecorationCollection,
    /// Cache the immutable base until the next Git status refresh.
    head: Option<Arc<str>>,
    revision: Option<u64>,
    requested: Option<u64>,
    colors: Option<[Hsla; 3]>,
    pending: Option<gpui::Task<()>>,
    pub changed: bool,
}

impl Gutter {
    pub fn new(collection: GutterDecorationCollection) -> Self {
        Self {
            collection,
            ..Default::default()
        }
    }

    pub fn invalidate(&mut self) {
        self.pending = None;
        self.revision = None;
        self.requested = None;
        self.head = None;
    }
}

/// A workspace can be a subdirectory of the repository. Use the literal
/// path relative to it. Do not run a text converter or fetch missing objects.
fn head_text(root: &Path, path: &Path) -> Option<Arc<str>> {
    let path = path.to_str()?;
    // Git's revision syntax uses forward slashes even on Windows. Backslashes
    // are valid filename characters on Unix and must be left alone there.
    #[cfg(windows)]
    let path = path.replace('\\', "/");
    let mut child = project_tools::quiet_command("git")
        .current_dir(root)
        .env("GIT_NO_LAZY_FETCH", "1")
        .args([
            "--no-optional-locks",
            "--literal-pathspecs",
            "cat-file",
            "blob",
        ])
        .arg(format!("HEAD:./{path}"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut text = String::new();
    let result = child
        .stdout
        .take()?
        .take(LIMIT as u64 + 1)
        .read_to_string(&mut text);
    if !child.wait().ok()?.success() || result.is_err() || text.len() > LIMIT || text.contains('\0')
    {
        return None;
    }
    Some(editor::Endings::detect(&text).load(&text).into())
}

fn changes(old: &str, new: &str, colors: [Hsla; 3]) -> Vec<GutterDecoration> {
    if old == new
        || [old, new]
            .iter()
            .any(|s| s.len() > LIMIT || s.split(['\r', '\n']).nth(LINE_LIMIT).is_some())
    {
        return Vec::new();
    }
    let diff = TextDiff::configure()
        .timeout(Duration::from_millis(75))
        .diff_lines(old, new);
    // The differ reports line indices. GPUI expects UTF-8 byte offsets,
    // including a zero-width range at the next line for a deletion.
    let mut offsets = Vec::with_capacity(diff.new_slices().len() + 1);
    offsets.push(0);
    for line in diff.new_slices() {
        offsets.push(offsets.last().unwrap() + line.len());
    }
    diff.ops()
        .iter()
        .filter_map(|op| {
            let color = match op.tag() {
                DiffTag::Equal => return None,
                DiffTag::Insert => colors[0],
                DiffTag::Replace => colors[1],
                DiffTag::Delete => colors[2],
            };
            let lines = op.new_range();
            Some(GutterDecoration::new(offsets[lines.start]..offsets[lines.end]).with_color(color))
        })
        .collect()
}

impl editor::Tab {
    pub fn update_gutter(
        &mut self,
        project: &project_tools::ProjectTools,
        root: Option<&Path>,
        u: &Ui,
        cx: &mut Context<ForgeShell>,
    ) {
        let (Some(state), Some(saved)) = (&self.state, &self.saved) else {
            return;
        };
        let colors = [u.status_success, u.accent_primary, u.status_error];
        let g = &mut self.gutter;
        let revision = project.revision;
        let refreshed = g.revision != Some(revision);
        if g.requested == Some(revision) && !g.changed && g.colors == Some(colors) {
            return;
        }
        // Mark the request now. A caret blink or another render must not
        // cancel and resubmit a diff while its baseline is loading.
        g.requested = Some(revision);
        let editing = std::mem::take(&mut g.changed);
        g.colors = Some(colors);
        g.pending = None;
        let current = state.read(cx).text();
        let status = if self.scratch {
            None
        } else {
            project.marker(&self.path)
        };
        if current.len() > LIMIT
            || saved.len() > LIMIT
            || (!self.dirty && !matches!(status, Some("M" | "A")))
        {
            g.revision = Some(revision);
            g.head = None;
            g.collection.clear(cx);
            return;
        }
        let source = match status {
            Some("M") if refreshed => root.map(|r| (r.to_path_buf(), self.path.clone())),
            _ => None,
        };
        let cached = if refreshed { None } else { g.head.clone() };
        let id = state.entity_id();
        let saved = saved.clone();
        let snapshot = current.clone();
        g.pending = Some(cx.spawn(async move |this, cx| {
            if editing {
                cx.background_executor()
                    .timer(Duration::from_millis(110))
                    .await;
            }
            let (head, marks) = cx
                .background_executor()
                .spawn(async move {
                    let head =
                        cached.or_else(|| source.and_then(|(root, file)| head_text(&root, &file)));
                    let old = if status == Some("A") {
                        "".into()
                    } else {
                        head.clone()
                            .unwrap_or_else(|| Arc::<str>::from(saved.to_string()))
                    };
                    let marks = changes(&old, &snapshot.to_string(), colors);
                    (head, marks)
                })
                .await;
            let _ = this.update(cx, |shell, cx| {
                if shell.project.revision != revision {
                    return;
                }
                let Some(tab) = shell.workspace.tabs.iter_mut().find(|tab| {
                    tab.state
                        .as_ref()
                        .is_some_and(|state| state.entity_id() == id)
                }) else {
                    return;
                };
                let g = &mut tab.gutter;
                if g.changed {
                    return;
                }
                g.revision = Some(revision);
                g.head = head;
                g.collection.set(marks, cx);
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gutter_distinguishes_insertions_modifications_and_deletions_in_utf8() {
        let colors = [
            rgb(0x00ff00).into(),
            rgb(0x0000ff).into(),
            rgb(0xff0000).into(),
        ];
        let before = "雪\nsecond\nthird\n";
        for (after, range, color) in [
            ("雪\nnew\nsecond\nthird\n", 4..8, colors[0]),
            ("雪\ncafé\nthird\n", 4..10, colors[1]),
            ("雪\nthird\n", 4..4, colors[2]),
            ("雪\nsecond\n", 11..11, colors[2]),
        ] {
            let result = changes(before, after, colors);
            assert_eq!(result.len(), 1);
            assert_eq!(result[0].range(), &range);
            assert_eq!(result[0].color(), Some(color));
        }
        assert!(changes(before, before, colors).is_empty());
        assert!(changes("", &"x".repeat(LIMIT + 1), colors).is_empty());
    }

    #[test]
    fn nested_project_reads_the_committed_version_even_after_staging() {
        let temp = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            assert!(
                project_tools::quiet_command("git")
                    .current_dir(temp.path())
                    .args([
                        "-c",
                        "user.name=Test",
                        "-c",
                        "user.email=test@example.invalid",
                        "-c",
                        "commit.gpgsign=false",
                        "-c",
                        "core.hooksPath=.git/empty-hooks"
                    ])
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            )
        };
        git(&["init", "-q"]);
        let dir = temp.path().join("nested");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let file = Path::new("src").join("example file");
        std::fs::write(dir.join(&file), "old\r\n").unwrap();
        git(&["add", "nested"]);
        git(&["commit", "-qm", "fixture"]);
        std::fs::write(dir.join(&file), "new\n").unwrap();
        git(&["add", "nested"]);
        assert_eq!(head_text(&dir, &file).as_deref(), Some("old\n"));
        assert!(head_text(&dir, Path::new("missing")).is_none());
    }
}
