use super::*;
use api::{Activity, ActivityKind, Repository};
use chrono::{DateTime, Local, NaiveDate, Timelike, Utc};
use view::{group, metrics, paragraph, portrait};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum History {
    #[default]
    Events,
    Repositories,
}

const CATEGORIES: [&str; 3] = ["Pushes", "Pull requests & reviews", "Other"];

fn category(kind: ActivityKind) -> usize {
    match kind {
        ActivityKind::Push => 0,
        ActivityKind::PullRequest | ActivityKind::Review => 1,
        _ => 2,
    }
}

fn event_icon(kind: ActivityKind) -> &'static str {
    use ActivityKind::*;
    match kind {
        Push => "commit",
        PullRequest => "profile-pull",
        Review => "checked",
        Issue => "info",
        Comment => "chat",
        Star => "rating",
        Fork => "profile-fork",
        Release => "package",
        Create => "plus-circle",
        Delete => "delete",
        Other => "pulse",
    }
}

fn date(at: DateTime<Utc>) -> NaiveDate {
    at.with_timezone(&Local).date_naive()
}

struct Bucket {
    label: String,
    counts: [usize; 3],
}

// Use calendar days, including across DST. A single active date has enough
// room for hourly detail. Older snapshots get equally sized multi-day bins.
fn buckets(events: &[Activity]) -> Vec<Bucket> {
    let Some(first) = events.last().map(|e| date(e.at)) else {
        return vec![];
    };
    let last = date(events[0].at);
    let span = (last - first).num_days() as usize + 1;
    let hourly = span == 1;
    let width = span.div_ceil(31);
    let count = if hourly { 24 } else { span.div_ceil(width) };
    let mut bins = (0..count)
        .map(|i| {
            let label = if hourly {
                format!("{i:02}:00")
            } else {
                let from = first + chrono::Days::new((i * width) as u64);
                let to = first + chrono::Days::new(((i * width + width - 1).min(span - 1)) as u64);
                if from == to {
                    from.format("%b %-d").to_string()
                } else {
                    format!("{} – {}", from.format("%b %-d"), to.format("%b %-d"))
                }
            };
            Bucket {
                label,
                counts: [0; 3],
            }
        })
        .collect::<Vec<_>>();
    for event in events {
        let i = if hourly {
            event.at.with_timezone(&Local).hour() as usize
        } else {
            (date(event.at) - first).num_days() as usize / width
        };
        bins[i].counts[category(event.kind)] += 1;
    }
    bins
}

fn tints(u: &Ui) -> [Hsla; 3] {
    [
        u.color(0x68afff, 0x227bd7),
        u.color(0xb59df7, 0x8460cf),
        u.color(0x61c8ab, 0x218e79),
    ]
}

fn chart(u: &Ui, events: &[Activity]) -> Div {
    let bins = buckets(events);
    let max = bins
        .iter()
        .map(|b| b.counts.iter().sum::<usize>())
        .max()
        .unwrap_or(1) as f32;
    let mut totals = [0; 3];
    let oldest = date(events.last().unwrap().at);
    let newest = date(events[0].at);
    let period = if oldest == newest {
        newest.format("%b %-d, %Y  ·  Hourly").to_string()
    } else {
        format!(
            "{} – {}",
            oldest.format("%b %-d, %Y"),
            newest.format("%b %-d, %Y")
        )
    };
    let colors = tints(u);
    let mut bars = row().h(u.p(72.)).gap(u.p(4.)).items_end();
    for (index, bucket) in bins.iter().enumerate() {
        let [pushes, prs, other] = bucket.counts;
        let hint = format!(
            "{}  ·  {pushes} pushes, {prs} PRs or reviews, {other} other",
            bucket.label
        );
        let mut bar = col()
            .flex_1()
            .h_full()
            .justify_end()
            .items_center()
            .id(("events-bin", index))
            .rounded(u.p(4.))
            .aria_label(hint.clone())
            .tooltip(u.hint(hint))
            .hover(|s| s.bg(u.hover()));
        let mut stack = col().w_full().max_w(u.p(39.)).flex_none();
        let top = bucket.counts.iter().rposition(|&n| n != 0);
        for (i, n) in bucket.counts.into_iter().enumerate().rev() {
            totals[i] += n;
            if n > 0 {
                stack = stack.child(
                    div()
                        .w_full()
                        .flex_none()
                        .h(u.p(68. * n as f32 / max).max(px(1.)))
                        .when(Some(i) == top, |d| d.rounded_t(u.p(3.)))
                        .bg(colors[i]),
                );
            }
        }
        bar = bar.child(stack).when(top.is_none(), |d| {
            d.child(
                div()
                    .h(u.p(2.))
                    .w_full()
                    .max_w(u.p(39.))
                    .bg(u.text_muted.opacity(0.3)),
            )
        });
        bars = bars.child(bar);
    }
    let mut legend = row().flex_wrap().gap(u.p(13.));
    for (i, total) in totals.into_iter().enumerate() {
        if total == 0 {
            continue;
        }
        legend = legend.child(
            row()
                .gap(u.p(5.))
                .child(u.dot(8., colors[i]))
                .child(u.sub(CATEGORIES[i]))
                .child(
                    u.label(total.to_string(), 12.5, u.text_primary)
                        .font_weight(FontWeight::SEMIBOLD),
                ),
        );
    }
    group(u)
        .gap(u.p(8.))
        .px(u.p(18.))
        .py(u.p(15.))
        .child(
            row()
                .gap(u.p(10.))
                .flex_wrap()
                .justify_between()
                .child(u.title(format!(
                    "{} recent public event{}",
                    events.len(),
                    if events.len() == 1 { "" } else { "s" }
                )))
                .child(u.sub(period)),
        )
        .child(bars)
        .child(
            row()
                .justify_between()
                .child(u.sub(bins.first().unwrap().label.clone()))
                .child(u.sub(bins.last().unwrap().label.clone())),
        )
        .child(legend)
}

impl Profile {
    pub(super) fn github_summary(
        &self,
        u: &Ui,
        mut body: Div,
        cx: &mut Context<ForgeShell>,
    ) -> Div {
        let snapshot = self.snapshot.as_ref().unwrap();
        let data = &snapshot.data;
        let public = data.source == Source::Public;
        let heading = if public {
            "Public preview  ·  Signed out"
        } else {
            "Signed in with GitHub"
        };
        let mut identity = col()
            .flex_1()
            .gap(u.p(4.))
            .child(
                row()
                    .gap(u.p(7.))
                    .flex_wrap()
                    .child(u.mark(if public { "globe" } else { "checked" }, 16., u.active()))
                    .child(
                        u.label(heading, 13., u.active())
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(space())
                    .child(
                        self.link(u, Action::OpenProfile, "View on GitHub", cx)
                            .tooltip(u.hint(data.url()))
                            .child(u.mark("arrow-out", 14., u.active())),
                    ),
            )
            .when(public, |d| {
                d.child(
                    u.label(
                        data.name.as_ref().unwrap_or(&data.login).clone(),
                        22.,
                        u.text_primary,
                    )
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_ellipsis(),
                )
            });
        if let Some(bio) = &data.bio {
            identity = identity.child(paragraph(u, bio.clone()));
        }
        let details = row()
            .flex_wrap()
            .gap(u.p(13.))
            .when(public, |d| {
                d.child(u.text(format!("@{}", data.login)).text_ellipsis())
            })
            .when_some(data.location.clone(), |d, location| {
                d.child(
                    row()
                        .min_w_0()
                        .gap(u.p(5.))
                        .child(u.icon("profile-location", 15.))
                        .child(u.sub(location).text_ellipsis()),
                )
            })
            .when_some(data.joined, |d, at| {
                d.child(
                    row()
                        .gap(u.p(5.))
                        .child(u.icon("profile-calendar", 15.))
                        .child(u.sub(format!("Joined {}", date(at).format("%b %Y")))),
                )
            });
        body = body
            .child(
                row()
                    .items_start()
                    .flex_none()
                    .gap(u.p(19.))
                    .when(public, |d| d.child(portrait(u, Some(snapshot), 74.)))
                    .child(identity.when(
                        public || data.location.is_some() || data.joined.is_some(),
                        |d| d.child(details),
                    )),
            )
            .child(metrics(
                u,
                [
                    ("repository", "Public repos", data.public_repos),
                    ("team", "Followers", data.followers),
                    ("person-add", "Following", data.following),
                    ("code", "Public gists", data.public_gists),
                ],
            ));
        if let Ok(events) = &data.events
            && !events.is_empty()
        {
            body = body.child(chart(u, events));
        }
        let mut switch = row()
            .self_start()
            .flex_none()
            .rounded(u.p(10.))
            .p(u.p(3.))
            .bg(u.hover());
        for (section, title) in [
            (History::Events, "Event history"),
            (History::Repositories, "Repositories"),
        ] {
            let active = self.history == section;
            switch = switch.child(
                self.hit(u, Action::History(section), title, cx)
                    .aria_selected(active)
                    .px(u.p(16.))
                    .py(u.p(5.))
                    .justify_center()
                    .when(active, |d| {
                        d.when(self.selected != Some(Action::History(section)), |d| {
                            d.shadow_sm()
                        })
                    })
                    .child(
                        u.label(
                            title,
                            13.,
                            if active {
                                u.text_primary
                            } else {
                                u.text_secondary
                            },
                        )
                        .font_weight(FontWeight::MEDIUM),
                    ),
            );
        }
        body = body.child(switch);
        let placeholder = |text: String| group(u).p(u.p(17.)).child(paragraph(u, text));
        match self.history {
            History::Events => match &data.events {
                Err(e) => body.child(placeholder(format!("Event history unavailable. {e}"))),
                Ok(events) if events.is_empty() => body.child(placeholder(
                    "GitHub returned no recent public events.".into(),
                )),
                Ok(events) => {
                    let mut list = group(u).p(u.p(5.));
                    let mut previous = None;
                    for (i, e) in events.iter().enumerate() {
                        let day = date(e.at);
                        if previous != Some(day) {
                            list = list.child(
                                u.label(
                                    day.format("%A, %b %-d, %Y").to_string(),
                                    12.5,
                                    u.text_secondary,
                                )
                                .font_weight(FontWeight::SEMIBOLD)
                                .ml(u.p(12.))
                                .mt(u.p(10.))
                                .mb(u.p(5.)),
                            );
                            previous = Some(day);
                        }
                        let label = format!("{}  ·  {}", e.title, e.repository);
                        list = list.child(
                            self.hit(u, Action::Event(i), label.clone(), cx)
                                .px(u.p(11.))
                                .py(u.p(8.))
                                .gap(u.p(12.))
                                .tooltip(u.hint(label))
                                .child(u.mark(event_icon(e.kind), 19., tints(u)[category(e.kind)]))
                                .child(
                                    col()
                                        .flex_1()
                                        .gap(u.p(2.))
                                        .child(
                                            u.text(e.title.clone())
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_ellipsis(),
                                        )
                                        .child(u.sub(e.repository.clone()).text_ellipsis_middle()),
                                )
                                .child(
                                    u.sub(e.at.with_timezone(&Local).format("%H:%M").to_string()),
                                )
                                .child(u.icon("arrow-out", 15.)),
                        );
                    }
                    body.child(col().flex_none().gap(u.p(9.))
                        .child(paragraph(u, "Up to 100 public events, in local time. GitHub may delay or omit activity."))
                        .child(list))
                }
            },
            History::Repositories => match &data.repositories {
                Err(e) => body.child(placeholder(format!("Repositories unavailable. {e}"))),
                Ok(repos) if repos.is_empty() => body.child(placeholder(
                    "GitHub returned no public repositories.".into(),
                )),
                Ok(repos) => {
                    let mut list = group(u).p(u.p(5.));
                    for (i, repo) in repos.iter().enumerate() {
                        list = list.child(self.repository(u, i, repo, cx));
                    }
                    body.child(
                        col()
                            .flex_none()
                            .gap(u.p(9.))
                            .child(paragraph(
                                u,
                                "Up to six public repositories, ordered by latest push.",
                            ))
                            .child(list),
                    )
                }
            },
        }
    }

    fn repository(
        &self,
        u: &Ui,
        i: usize,
        repo: &Repository,
        cx: &mut Context<ForgeShell>,
    ) -> impl IntoElement + use<> {
        let mut details = vec![];
        if let Some(lang) = &repo.language {
            details.push(lang.clone());
        }
        if let Some(at) = repo.pushed_at {
            details.push(format!("Pushed {}", date(at).format("%b %-d, %Y")));
        }
        let mut r = self
            .hit(u, Action::Repo(i), repo.name.clone(), cx)
            .px(u.p(11.))
            .py(u.p(12.))
            .gap(u.p(11.))
            .tooltip(u.hint(repo.url.clone()))
            .child(u.mark("repository", 21., u.active()))
            .child(
                col()
                    .flex_1()
                    .gap(u.p(2.))
                    .child(
                        u.text(repo.name.clone())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_ellipsis(),
                    )
                    .when(!details.is_empty(), |d| {
                        d.child(u.sub(details.join("  ·  ")).text_ellipsis())
                    }),
            );
        for (icon, n) in [("rating", repo.stars), ("profile-fork", repo.forks)] {
            if let Some(n) = n {
                r = r.child(
                    row()
                        .gap(u.p(5.))
                        .child(u.icon(icon, 14.))
                        .child(u.sub(n.to_string())),
                );
            }
        }
        r.child(u.icon("arrow-out", 15.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(days_ago: i64, kind: ActivityKind) -> Activity {
        Activity {
            kind,
            at: "2026-12-21T12:00:00Z".parse::<DateTime<Utc>>().unwrap()
                - chrono::Duration::days(days_ago),
            repository: "demo/trails".into(),
            title: String::new(),
            url: String::new(),
        }
    }

    #[test]
    fn histogram_preserves_events_zero_days_and_category_boundaries() {
        use ActivityKind::*;
        assert!(buckets(&[]).is_empty());
        let one_day = buckets(&[event(0, Push), event(0, Review)]);
        assert_eq!(one_day.len(), 24);
        assert_eq!(one_day.iter().filter(|b| b.counts == [1, 1, 0]).count(), 1);
        let days = buckets(&[event(0, PullRequest), event(2, Comment)]);
        assert_eq!(
            days.iter().map(|b| b.counts).collect::<Vec<_>>(),
            [[0, 0, 1], [0, 0, 0], [0, 1, 0]]
        );
        let long = buckets(&[event(0, Fork), event(110, Review), event(110, Push)]);
        assert!(long.len() <= 31);
        assert_eq!(long[0].counts, [1, 1, 0]);
        assert_eq!(long.last().unwrap().counts, [0, 0, 1]);
    }
}
