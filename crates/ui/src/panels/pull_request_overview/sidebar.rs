use crate::gpui_component::{Icon, Sizable, tooltip::Tooltip};
use crate::{
    actions::PullRequestMetadataField,
    icons::Octicon,
    panels::ImmediateTooltip,
    people::{link_to_profile, render_avatar, render_initial_avatar},
    pull_request_detail::PullRequestDetailView,
    visual::{Tone, color, layout, tone_colors},
};
use gpui::{
    AnyElement, Context, Div, IntoElement, Rgba, SharedString, Stateful, div, prelude::*, px, rgb,
};
use harbor_domain::{
    Label, PullRequest, PullRequestPerson, PullRequestTeam,
    reviews::{PullRequestReviewer, ReviewerStatus, pull_request_reviewers},
};

impl PullRequestDetailView {
    pub(super) fn render_pull_request_properties(
        &self,
        pr: &PullRequest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let author = PullRequestPerson {
            login: pr.author.clone(),
            avatar_url: pr.author_avatar_url.clone(),
        };
        let reviewers = pull_request_reviewers(
            &pr.requested_reviewers,
            self.review_state.pull_request_reviews(),
        );
        let has_reviewers = !reviewers.is_empty() || !pr.requested_teams.is_empty();

        div()
            .debug_selector(|| "pull-request-people-card".to_string())
            .mt_3()
            .pt_3()
            .border_t_1()
            .border_color(color::border())
            .flex()
            .flex_col()
            .child(render_overview_section(
                "Author",
                div()
                    .debug_selector(|| "pull-request-author".to_string())
                    .child(render_people_row(std::slice::from_ref(&author)))
                    .into_any_element(),
            ))
            .child(self.render_metadata_property(
                "Reviewers",
                PullRequestMetadataField::Reviewer,
                "Add reviewer",
                has_reviewers.then(|| render_reviewers_row(&reviewers, &pr.requested_teams)),
                cx,
            ))
            .child(self.render_metadata_property(
                "Assignees",
                PullRequestMetadataField::Assignee,
                "Unassigned",
                (!pr.assignees.is_empty()).then(|| render_people_row(&pr.assignees)),
                cx,
            ))
            .child(self.render_metadata_property(
                "Labels",
                PullRequestMetadataField::Label,
                "Add label",
                (!pr.labels.is_empty()).then(|| render_labels_row(&pr.labels)),
                cx,
            ))
            .into_any_element()
    }

    /// An empty value shows the add control as inline text; filled values keep a plus button.
    fn render_metadata_property(
        &self,
        title: &'static str,
        field: PullRequestMetadataField,
        empty_label: &'static str,
        values: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        match values {
            Some(values) => render_property_row(
                title,
                values,
                Some(self.render_metadata_add_control(field, None, cx)),
            ),
            None => render_property_row(
                title,
                self.render_metadata_add_control(field, Some(empty_label), cx),
                None,
            ),
        }
    }
}

const PROPERTY_LABEL_WIDTH: f32 = 72.0;
const PROPERTY_LINE_HEIGHT: f32 = 26.0;

fn render_overview_section(title: &'static str, body: AnyElement) -> impl IntoElement {
    render_property_row(title, body, None)
}

fn render_property_row(
    title: &'static str,
    body: AnyElement,
    action: Option<AnyElement>,
) -> impl IntoElement {
    div()
        .id(title)
        .w_full()
        .min_w_0()
        .min_h(px(32.0))
        .py_1()
        .flex()
        .items_start()
        .gap_3()
        // Label, value and action share one first-line height so their text lines up.
        .child(
            div()
                .w(layout::scaled(PROPERTY_LABEL_WIDTH))
                .h(layout::scaled(PROPERTY_LINE_HEIGHT))
                .flex_none()
                .flex()
                .items_center()
                .text_size(layout::scaled(13.0))
                .text_color(color::text_muted())
                .child(title),
        )
        // A flex body keeps inline controls at their own width instead of stretching.
        .child(
            div()
                .flex_1()
                .min_w_0()
                .min_h(layout::scaled(PROPERTY_LINE_HEIGHT))
                .flex()
                .items_center()
                .child(body),
        )
        .children(action.map(|action| {
            div()
                .flex_none()
                .h(layout::scaled(PROPERTY_LINE_HEIGHT))
                .flex()
                .items_center()
                .child(action)
        }))
}

fn render_people_row(people: &[PullRequestPerson]) -> AnyElement {
    render_wrapping_row(people.iter().map(render_person_chip).collect())
}

fn reviewer_status_presentation(status: ReviewerStatus) -> (&'static str, Octicon, Tone) {
    match status {
        ReviewerStatus::Requested => ("Review requested", Octicon::Clock, Tone::Warning),
        ReviewerStatus::Commented => ("Commented", Octicon::Eye, Tone::Info),
        ReviewerStatus::Approved => ("Approved", Octicon::Check, Tone::Success),
        ReviewerStatus::ChangesRequested => ("Changes requested", Octicon::X, Tone::Danger),
    }
}

fn render_reviewers_row(
    reviewers: &[PullRequestReviewer],
    teams: &[PullRequestTeam],
) -> AnyElement {
    let mut chips = Vec::with_capacity(reviewers.len() + teams.len());
    chips.extend(reviewers.iter().map(render_reviewer_chip));
    chips.extend(teams.iter().map(render_team_chip));

    render_wrapping_row(chips)
}

fn render_labels_row(labels: &[Label]) -> AnyElement {
    render_wrapping_row(labels.iter().map(render_label_chip).collect())
}

fn render_wrapping_row(children: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .min_w_0()
        .children(children)
        .into_any_element()
}

fn render_person_chip(person: &PullRequestPerson) -> AnyElement {
    let login = person.login.clone();
    let selector = format!("pull-request-person-{login}");
    render_person_link(&login)
        .debug_selector(move || selector.clone())
        .child(render_avatar(
            &person.login,
            person.avatar_url.as_deref(),
            18.0,
        ))
        .child(render_chip_label(login))
        .into_any_element()
}

fn render_reviewer_chip(reviewer: &PullRequestReviewer) -> AnyElement {
    let login = reviewer.person.login.clone();
    let selector = format!("pull-request-person-{login}");
    let status_selector = format!("pull-request-review-status-{login}");
    let (status_label, status_icon, status_tone) = reviewer_status_presentation(reviewer.status);
    let status_colors = tone_colors(status_tone);

    render_person_link(&login)
        .debug_selector(move || selector.clone())
        .child(render_avatar(
            &reviewer.person.login,
            reviewer.person.avatar_url.as_deref(),
            18.0,
        ))
        .child(render_chip_label(login.clone()))
        .child(ImmediateTooltip::new(
            format!("pull-request-review-status-tooltip-{login}"),
            status_label,
            div()
                .debug_selector(move || status_selector.clone())
                .flex_none()
                .child(
                    Icon::new(status_icon)
                        .xsmall()
                        .text_color(status_colors.text),
                ),
        ))
        .into_any_element()
}

fn render_team_chip(team: &PullRequestTeam) -> AnyElement {
    let label = if team.name.trim().is_empty() {
        team.slug.clone()
    } else {
        team.name.clone()
    };

    render_person()
        .child(render_initial_avatar(&label, 18.0))
        .child(render_chip_label(label))
        .into_any_element()
}

fn render_label_chip(label: &Label) -> AnyElement {
    let selector = format!("pull-request-label-{}", label.name);
    let swatch = label
        .color
        .as_deref()
        .and_then(parse_label_color)
        .unwrap_or_else(|| tone_colors(Tone::Neutral).text);

    render_chip()
        .debug_selector(move || selector.clone())
        .child(div().size(px(8.0)).flex_none().rounded_full().bg(swatch))
        .child(render_chip_label(label.name.clone()))
        .into_any_element()
}

fn render_chip_label(label: String) -> impl IntoElement {
    let label: SharedString = label.into();
    div()
        .id(format!("property-value-{label}"))
        .min_w_0()
        .truncate()
        .child(label.clone())
        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
}

fn render_chip() -> Div {
    div()
        .flex_none()
        .min_w_0()
        .max_w_full()
        .flex()
        .items_center()
        .gap_1p5()
        .rounded_full()
        .border_1()
        .border_color(color::border())
        .pl_2()
        .pr_2p5()
        .py_0p5()
        .text_xs()
        .text_color(color::text_secondary())
}

fn render_person_link(login: &str) -> Stateful<Div> {
    link_to_profile(
        render_person()
            .id(SharedString::from(format!(
                "pull-request-person-link-{login}"
            )))
            .hover(|person| person.text_color(color::accent_hover())),
        login,
    )
}

fn render_person() -> Div {
    div()
        .flex_none()
        .min_w_0()
        .max_w_full()
        .flex()
        .items_center()
        .gap_2()
        .text_size(layout::scaled(13.0))
        .text_color(color::text_primary())
}

pub(crate) fn parse_label_color(color: &str) -> Option<Rgba> {
    let color = color.trim().trim_start_matches('#');
    if color.len() != 6 || !color.chars().all(|character| character.is_ascii_hexdigit()) {
        return None;
    }

    u32::from_str_radix(color, 16).ok().map(rgb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_label_colors() {
        assert!(parse_label_color("34d399").is_some());
        assert!(parse_label_color("#34d399").is_some());
        assert!(parse_label_color("bad").is_none());
        assert!(parse_label_color("zzzzzz").is_none());
    }
}
