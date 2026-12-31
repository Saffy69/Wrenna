//! The pointer and keyboard follow the same repository operations. Moving
//! through commands is local, even when the highlighted operation reads GitHub.
use super::*;

const LOCAL: &[Op] = &[Op::LocalHistory, Op::LocalCompare];
const BROWSE: &[Op] = &[
    Op::Repos,
    Op::Issues,
    Op::Pulls,
    Op::Branches,
    Op::Commits,
    Op::Activity,
    Op::Compare,
];
const CREATE: &[Op] = &[Op::CreateRepo, Op::Issue, Op::Pull];
const SYNC: &[Op] = &[Op::Clone, Op::Fetch, Op::FastForward, Op::Push];
const THREAD: &[Op] = &[
    Op::View,
    Op::Comments,
    Op::Comment,
    Op::Edit,
    Op::Close,
    Op::Reopen,
];
const REVIEW: &[Op] = &[Op::Review, Op::Approve, Op::RequestChanges, Op::Merge];

pub(super) fn icon(op: Op) -> &'static str {
    use Op::*;
    match op {
        LocalHistory => "history",
        LocalCompare | Compare => "diff",
        Repos => "repository",
        Issues => "circle",
        Pulls | Pull => "profile-pull",
        Activity => "pulse",
        Branches => "branch",
        Commits => "commit",
        Issue | CreateRepo => "plus-circle",
        Clone => "downloads",
        Fetch => "refresh",
        FastForward => "down",
        Push => "up",
        View => "doc",
        Comments => "threads",
        Comment => "chat",
        Edit => "pencil",
        Close => "close",
        Reopen => "refresh",
        Review => "code",
        Approve => "check",
        RequestChanges => "reply",
        Merge => "merge",
    }
}

impl Hub {
    pub(super) fn can_page(&self, forward: bool) -> bool {
        let op = self.query.operation;
        if self.review
            || self.job.is_some()
            || !(op.paged() || op == Op::LocalHistory || self.query.single_commit())
        {
            return false;
        }
        if !forward {
            return self.query.page > 1;
        }
        let header = usize::from(op == Op::Review || self.query.single_commit());
        self.query.page < 10_000 && self.rows.len() == 30 + header
    }

    pub(super) fn change_page(&mut self, forward: bool) -> bool {
        if !self.can_page(forward) {
            return false;
        }
        if self.query.single_commit()
            && let Some(header) = self.rows.first()
            && self.query.head != header.key
        {
            // A branch may have advanced since the first page. Keep all file
            // pages on the same commit and display that revision in the form.
            self.query.head = header.key.clone();
            self.reset_fields();
        }
        self.query.page = if forward {
            self.query.page.max(1) + 1
        } else {
            self.query.page - 1
        };
        true
    }

    pub(super) fn restore_list(&mut self) -> bool {
        let Some(previous) = self.previous.pop() else {
            return false;
        };
        self.reset_fields();
        self.query = previous.query;
        self.rows = previous.rows;
        self.scroll = previous.scroll;
        self.status = previous.status;
        self.result_focus = Some(previous.selected);
        self.navigation = None;
        self.failed = false;
        self.selected_pull = false;
        self.reviewed = None;
        self.expanded.clear();
        true
    }

    pub(super) fn groups(&self) -> Vec<(&'static str, &'static [Op])> {
        let mut groups = vec![("Local", LOCAL), ("GitHub", BROWSE)];
        if self.query.operation.numbered() {
            let pull = self.selected_pull || REVIEW.contains(&self.query.operation);
            groups.push((if pull { "Pull request" } else { "Issue" }, THREAD));
            if pull {
                groups.push(("Review", REVIEW));
            }
        } else {
            groups.extend([("Sync", SYNC), ("Create", CREATE)]);
        }
        groups
    }

    pub(super) fn selectable(&self, row: &Row) -> bool {
        if row.file.is_some() {
            return !row.detail.is_empty();
        }
        !row.key.is_empty()
            && row.pull_request.is_none()
            && matches!(
                self.query.operation,
                Op::Repos
                    | Op::CreateRepo
                    | Op::Issues
                    | Op::Pulls
                    | Op::Pull
                    | Op::Issue
                    | Op::Close
                    | Op::Reopen
                    | Op::Edit
                    | Op::Commits
                    | Op::Branches
                    | Op::LocalHistory
            )
    }

    pub(super) fn toggle_patch(&mut self, i: usize) {
        if !self.expanded.remove(&i)
            && self
                .rows
                .get(i)
                .is_some_and(|row| row.file.is_some() && !row.detail.is_empty())
        {
            self.expanded.insert(i);
        }
    }

    pub(super) fn move_result(&mut self, backward: bool) {
        let n = self.rows.len();
        let start = self
            .result_focus
            .unwrap_or(if backward { 0 } else { n.saturating_sub(1) });
        for step in 1..=n {
            let next = (start + if backward { n - step } else { step }) % n;
            if self.selectable(&self.rows[next]) {
                self.result_focus = Some(next);
                // The scroll view has one heading followed by one child per result.
                self.scroll.scroll_to_item(next + 1);
                return;
            }
        }
    }

    pub(super) fn move_navigation(&mut self, backward: bool) {
        let ops: Vec<_> = self
            .groups()
            .into_iter()
            .flat_map(|(_, ops)| ops)
            .copied()
            .collect();
        let current = self.navigation.unwrap_or(self.query.operation);
        let i = ops.iter().position(|&op| op == current).unwrap_or(0);
        let next = (i + if backward { ops.len() - 1 } else { 1 }) % ops.len();
        self.navigation = Some(ops[next]);
        self.navigation_scroll.scroll_to_item(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_skip_information_only_rows_and_wrap_in_both_directions() {
        let mut hub = Hub::default();
        hub.query.operation = Op::LocalHistory;
        hub.move_result(false);
        assert_eq!(hub.result_focus, None);
        hub.rows = vec![
            Row::default(),
            Row {
                key: "a".into(),
                ..Row::default()
            },
            Row::default(),
            Row {
                key: "b".into(),
                ..Row::default()
            },
        ];
        for (backward, index) in [(false, 1), (false, 3), (false, 1), (true, 3), (true, 1)] {
            hub.move_result(backward);
            assert_eq!(hub.result_focus, Some(index));
        }
        hub.toggle_patch(1);
        assert!(hub.expanded.is_empty());
    }

    #[test]
    fn commit_paging_pins_the_resolved_revision_and_skips_the_heading() {
        let mut hub = Hub::default();
        hub.query.operation = Op::Compare;
        hub.query.head = "main".into();
        hub.rows = vec![Row::default(); 30];
        hub.rows[0].key = "a".repeat(40);
        assert!(!hub.change_page(false));
        assert!(!hub.change_page(true));
        hub.rows.push(Row::default());
        assert!(hub.change_page(true));
        assert_eq!(hub.query.head, "a".repeat(40));
        assert_eq!(hub.query.page, 2);
        hub.rows.clear();
        assert!(hub.change_page(false));
        assert_eq!(hub.query.page, 1);
        hub.query.base = "base".into();
        hub.rows = vec![Row::default(); 30];
        assert!(!hub.change_page(true));
    }

    #[test]
    fn going_back_restores_the_result_page_and_selection_without_loading() {
        let mut hub = Hub::default();
        hub.query.operation = Op::LocalCompare;
        hub.expanded.insert(0);
        hub.previous.push(ResultList {
            query: Query {
                operation: Op::LocalHistory,
                page: 4,
                ..Default::default()
            },
            rows: vec![Row {
                key: "commit".into(),
                ..Default::default()
            }],
            selected: 0,
            status: "1 result".into(),
            scroll: ScrollHandle::new(),
        });
        assert!(hub.restore_list());
        assert_eq!(hub.query.operation, Op::LocalHistory);
        assert_eq!(hub.query.page, 4);
        assert_eq!(hub.result_focus, Some(0));
        assert_eq!(hub.rows[0].key, "commit");
        assert!(hub.expanded.is_empty());
        assert!(hub.job.is_none());
        assert!(!hub.restore_list());
    }

    #[test]
    fn navigation_only_previews_commands_and_tracks_pull_context() {
        let mut hub = Hub::default();
        for &op in LOCAL
            .iter()
            .chain(BROWSE)
            .chain(SYNC)
            .chain(CREATE)
            .chain(THREAD)
            .chain(REVIEW)
        {
            hub.query.operation = op;
            hub.navigation = None;
            hub.move_navigation(false);
            assert_ne!(hub.navigation, Some(op));
            hub.move_navigation(true);
            assert_eq!(hub.navigation, Some(op));
            assert_eq!(hub.query.operation, op);
            assert!(!hub.review && hub.job.is_none());
        }
        hub.query.operation = Op::View;
        assert!(!hub.groups().iter().any(|(_, ops)| ops.contains(&Op::Merge)));
        hub.selected_pull = true;
        assert!(hub.groups().iter().any(|(_, ops)| ops.contains(&Op::Merge)));
    }
}
