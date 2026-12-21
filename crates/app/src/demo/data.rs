use chrono::{DateTime, TimeDelta, Utc};
use harbor_domain::{
    CheckConclusion, CheckRun, CheckStatus, DiffFile, FileViewedState, Label, MergeQueueState,
    MergeState, PullRequest, PullRequestComment, PullRequestCommit, PullRequestMergeCapabilities,
    PullRequestMetadataOptions, PullRequestPerson, PullRequestReview, PullRequestReviewState,
    PullRequestStackMembership, PullRequestState, PullRequestTeam, ReactionContent, RepoId,
    ReviewComment, ReviewCommentPosition, ReviewCommentRange, ReviewDecision, ReviewReaction,
    ReviewSide, ReviewThread, ReviewThreadState, Workflow, WorkflowJob, WorkflowRun, WorkflowState,
    WorkflowStep, checks_summary_from_runs,
    notifications::{NotificationReason, NotificationSubject, NotificationThread},
};
use serde::Deserialize;
use std::collections::HashMap;

/// The signed-in demo account.
pub(super) const VIEWER: &str = "jordan-lee";
const LENA: &str = "lena-park";
const DEVON: &str = "devon-ortiz";
const SAM: &str = "sam-whitfield";
const PRIYA: &str = "priya-nair";
const TOMAS: &str = "tomas-kral";
pub(super) const PEOPLE: [&str; 6] = [VIEWER, LENA, DEVON, SAM, PRIYA, TOMAS];

const CI_WORKFLOW_ID: u64 = 4_210_771;
const STACK_NUMBER: u64 = 12;

const LABELS: &[(&str, &str)] = &[
    ("enhancement", "a2eeef"),
    ("bug", "d73a4a"),
    ("probe", "5319e7"),
    ("alerts", "fbca04"),
    ("web", "1d76db"),
    ("config", "c5def5"),
    ("docs", "0075ca"),
];

pub(super) fn repository() -> RepoId {
    RepoId::new("beacon-dev", "beacon")
}

/// The demo repository and the empty ones pinned beside it in the repository sidebar.
pub(super) fn pinned_repositories() -> Vec<RepoId> {
    vec![
        repository(),
        RepoId::new("beacon-dev", "beacon-agent"),
        RepoId::new("beacon-dev", "status-site"),
    ]
}

pub(super) struct DemoData {
    pub(super) pull_requests: Vec<DemoPullRequest>,
    pub(super) workflows: Vec<Workflow>,
    pub(super) workflow_runs: Vec<WorkflowRun>,
    pub(super) notifications: Vec<NotificationThread>,
    pub(super) metadata_options: PullRequestMetadataOptions,
}

pub(super) struct DemoPullRequest {
    pub(super) pull_request: PullRequest,
    pub(super) files: Vec<DiffFile>,
    pub(super) commits: Vec<PullRequestCommit>,
    pub(super) commit_files: HashMap<String, Vec<DiffFile>>,
    pub(super) reviews: Vec<PullRequestReview>,
    pub(super) comments: Vec<PullRequestComment>,
    pub(super) threads: Vec<ReviewThread>,
    pub(super) check_runs: Vec<CheckRun>,
}

/// The changed files of each demo pull request, taken from real branches of the demo project.
#[derive(Deserialize)]
struct DemoFiles {
    files: Vec<DiffFile>,
    /// Each commit's files, oldest first, for pull requests with more than one commit.
    #[serde(default)]
    commit_files: Vec<Vec<DiffFile>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ci {
    Passed,
    Failed,
    Running,
}

/// What differs between the demo pull requests; [`DemoData::new`] fills in the rest.
struct Spec {
    number: u64,
    title: &'static str,
    body: &'static str,
    author: &'static str,
    head_ref: &'static str,
    base_ref: &'static str,
    state: PullRequestState,
    is_draft: bool,
    review_decision: Option<ReviewDecision>,
    merge_state: MergeState,
    labels: &'static [&'static str],
    requested_reviewers: &'static [&'static str],
    requested_teams: &'static [&'static str],
    stack_position: Option<usize>,
    ci: Ci,
    created_minutes_ago: i64,
    updated_minutes_ago: i64,
    /// Message and author of each commit, oldest first.
    commits: &'static [(&'static str, &'static str)],
}

impl Spec {
    const fn open(number: u64, title: &'static str, author: &'static str) -> Self {
        Self {
            number,
            title,
            body: "",
            author,
            head_ref: "",
            base_ref: "main",
            state: PullRequestState::Open,
            is_draft: false,
            review_decision: Some(ReviewDecision::ReviewRequired),
            merge_state: MergeState::Blocked,
            labels: &[],
            requested_reviewers: &[],
            requested_teams: &[],
            stack_position: None,
            ci: Ci::Passed,
            created_minutes_ago: 0,
            updated_minutes_ago: 0,
            commits: &[],
        }
    }
}

impl DemoData {
    pub(super) fn new(now: DateTime<Utc>) -> Self {
        let mut files = serde_json::from_str::<HashMap<u64, DemoFiles>>(include_str!("files.json"))
            .unwrap_or_else(|error| {
                tracing::error!(%error, "failed to read the demo pull request files");
                HashMap::new()
            });
        let ago = |minutes: i64| now - TimeDelta::minutes(minutes);

        let mut pull_requests = Vec::new();
        let mut workflow_runs = Vec::new();
        for spec in specs() {
            let DemoFiles {
                files: mut pull_request_files,
                commit_files,
            } = files.remove(&spec.number).unwrap_or(DemoFiles {
                files: Vec::new(),
                commit_files: Vec::new(),
            });
            if spec.number == 141 {
                for file in &mut pull_request_files {
                    if matches!(file.path.as_str(), "README.md" | "src/retry.rs") {
                        file.viewed_state = FileViewedState::Viewed;
                    }
                }
            }

            let commit_count = spec.commits.len() as i64;
            let commits = spec
                .commits
                .iter()
                .enumerate()
                .map(|(index, (message, author))| PullRequestCommit {
                    sha: fake_sha(spec.number * 100 + index as u64),
                    message: message.to_string(),
                    author: author.to_string(),
                    author_avatar_url: None,
                    authored_at: Some(ago(spec.created_minutes_ago
                        - (spec.created_minutes_ago - spec.updated_minutes_ago) * index as i64
                            / commit_count.max(1))),
                })
                .collect::<Vec<_>>();
            let head_sha = commits
                .last()
                .map(|commit| commit.sha.clone())
                .unwrap_or_else(|| fake_sha(spec.number));
            let mut commit_file_map = commits
                .iter()
                .zip(commit_files)
                .map(|(commit, files)| (commit.sha.clone(), files))
                .collect::<HashMap<_, _>>();
            commit_file_map
                .entry(head_sha.clone())
                .or_insert_with(|| pull_request_files.clone());

            let run = workflow_run(
                spec.number + 9_000,
                spec.number,
                spec.ci,
                spec.head_ref,
                &head_sha,
                "pull_request",
                spec.author,
                ago(spec.updated_minutes_ago),
            );
            let check_runs = check_runs(&run);
            workflow_runs.push(run);

            let threads = threads(spec.number, &ago);
            let pull_request = PullRequest {
                repo: repository(),
                node_id: format!("demo-pull-request-{}", spec.number),
                number: spec.number,
                title: spec.title.to_string(),
                body: Some(spec.body.to_string()),
                author: spec.author.to_string(),
                author_avatar_url: None,
                url: format!("https://github.com/beacon-dev/beacon/pull/{}", spec.number),
                state: spec.state,
                is_draft: spec.is_draft,
                head_ref: spec.head_ref.to_string(),
                base_ref: spec.base_ref.to_string(),
                head_sha,
                is_cross_repository: false,
                review_decision: spec.review_decision,
                merge_state: Some(spec.merge_state),
                merge_capabilities: PullRequestMergeCapabilities {
                    queue_state: MergeQueueState::Disabled,
                    ..Default::default()
                },
                stack: spec
                    .stack_position
                    .map(|position| PullRequestStackMembership {
                        number: STACK_NUMBER,
                        position,
                        size: 3,
                        base_ref: "main".to_string(),
                    }),
                labels: spec.labels.iter().map(|name| label(name)).collect(),
                assignees: vec![person(spec.author)],
                requested_reviewers: spec
                    .requested_reviewers
                    .iter()
                    .map(|login| person(login))
                    .collect(),
                requested_teams: spec
                    .requested_teams
                    .iter()
                    .map(|name| PullRequestTeam {
                        name: name.to_string(),
                        slug: name.to_lowercase(),
                    })
                    .collect(),
                checks_summary: checks_summary_from_runs(&check_runs),
                unresolved_threads: threads
                    .iter()
                    .filter(|thread| thread.state == ReviewThreadState::Unresolved)
                    .count(),
                created_at: Some(ago(spec.created_minutes_ago)),
                updated_at: Some(ago(spec.updated_minutes_ago)),
            };
            pull_requests.push(DemoPullRequest {
                pull_request,
                files: pull_request_files,
                commits,
                commit_files: commit_file_map,
                reviews: reviews(spec.number, &ago),
                comments: comments(spec.number, &ago),
                threads,
                check_runs,
            });
        }

        for (index, minutes_ago) in [95, 400, 1_500, 2_900].into_iter().enumerate() {
            workflow_runs.push(workflow_run(
                9_000 + index as u64,
                120 + index as u64,
                Ci::Passed,
                "main",
                &fake_sha(index as u64 + 1),
                "push",
                SAM,
                ago(minutes_ago),
            ));
        }
        workflow_runs.sort_by_key(|run| std::cmp::Reverse(run.created_at));

        let people = PEOPLE.into_iter().map(person).collect::<Vec<_>>();
        Self {
            pull_requests,
            workflows: vec![Workflow {
                id: CI_WORKFLOW_ID,
                name: "CI".to_string(),
                path: ".github/workflows/ci.yml".to_string(),
                state: WorkflowState::Active,
                html_url: "https://github.com/beacon-dev/beacon/actions/workflows/ci.yml"
                    .to_string(),
                badge_url: None,
                created_at: ago(60 * 24 * 90),
                updated_at: ago(60 * 24 * 7),
            }],
            workflow_runs,
            notifications: notifications(&ago),
            metadata_options: PullRequestMetadataOptions {
                reviewers: people.clone(),
                assignees: people,
                labels: LABELS.iter().map(|(name, _)| label(name)).collect(),
            },
        }
    }
}

fn specs() -> [Spec; 10] {
    [
        Spec {
            body: "Probes that fail once are usually a blip: a dropped packet or a slow DNS answer. \
                   Reporting them as down straight away pages people for nothing.\n\n\
                   This retries a failed probe with exponential backoff before reporting it.\n\n\
                   - `retry.rs` adds a small `RetryPolicy` (attempts, base delay, max delay)\n\
                   - `probe::check` retries through it and reports the last failure\n\
                   - `retry_attempts` and `retry_base_delay_ms` can be set in `beacon.conf`\n\n\
                   ### Testing\n\n\
                   `cargo test`, plus a night against the staging targets with `retry_attempts 3`: \
                   no false DOWNs.",
            head_ref: "lena/retry-backoff",
            labels: &["enhancement", "probe"],
            requested_reviewers: &[VIEWER],
            created_minutes_ago: 60 * 26,
            updated_minutes_ago: 25,
            commits: &[
                (
                    "feat(probe): add a retry policy with exponential backoff",
                    LENA,
                ),
                (
                    "feat(probe): retry failed probes before reporting them down",
                    LENA,
                ),
                (
                    "feat(config): read retry settings from the config file",
                    LENA,
                ),
                ("chore: document the retry settings", LENA),
            ],
            ..Spec::open(
                141,
                "feat(probe): retry failed probes with exponential backoff",
                LENA,
            )
        },
        Spec {
            body: "Posts a message to Slack when a target goes down or comes back, instead of \
                   the cron job that tails the log.\n\n\
                   Messages look like `:red_circle: *api* is DOWN - connection refused`.",
            head_ref: "devon/slack-alerts",
            labels: &["alerts"],
            requested_reviewers: &[VIEWER, PRIYA],
            requested_teams: &["Platform"],
            ci: Ci::Failed,
            created_minutes_ago: 60 * 5,
            updated_minutes_ago: 58,
            commits: &[(
                "feat(alerts): format slack messages when a target changes state",
                DEVON,
            )],
            ..Spec::open(
                140,
                "feat(alerts): format slack messages when a target changes state",
                DEVON,
            )
        },
        Spec {
            body: "Last part of the history stack: a small table under each target on the \
                   status page with its last 20 results.\n\n\
                   Depends on #138.",
            head_ref: "jordan/history-view",
            base_ref: "jordan/history-api",
            labels: &["web"],
            requested_reviewers: &[PRIYA],
            stack_position: Some(3),
            ci: Ci::Running,
            created_minutes_ago: 60 * 20,
            updated_minutes_ago: 4,
            commits: &[("feat(web): render probe history on the status page", VIEWER)],
            ..Spec::open(
                139,
                "feat(web): render probe history on the status page",
                VIEWER,
            )
        },
        Spec {
            body: "Serves `GET /history/<target>` from the store added in #137, as JSON.\n\n\
                   Unknown targets return 404 rather than an empty list.",
            head_ref: "jordan/history-api",
            base_ref: "jordan/history-store",
            labels: &["enhancement"],
            review_decision: Some(ReviewDecision::Approved),
            merge_state: MergeState::Clean,
            stack_position: Some(2),
            created_minutes_ago: 60 * 21,
            updated_minutes_ago: 60 * 3,
            commits: &[("feat(history): serve recent results over http", VIEWER)],
            ..Spec::open(138, "feat(history): serve recent results over http", VIEWER)
        },
        Spec {
            body: "Keeps the last 100 results per target in a ring buffer so the next two \
                   pull requests can show them.\n\n\
                   Nothing reads it yet; #138 and #139 build on this.",
            head_ref: "jordan/history-store",
            labels: &["enhancement"],
            review_decision: Some(ReviewDecision::Approved),
            merge_state: MergeState::Clean,
            stack_position: Some(1),
            created_minutes_ago: 60 * 22,
            updated_minutes_ago: 60 * 2,
            commits: &[("feat(history): keep recent results per target", VIEWER)],
            ..Spec::open(137, "feat(history): keep recent results per target", VIEWER)
        },
        Spec {
            body: "`interval 0` made beacon probe in a tight loop and pin a core. \
                   It is now a config error.",
            head_ref: "sam/interval-validation",
            labels: &["bug", "config"],
            review_decision: Some(ReviewDecision::Approved),
            merge_state: MergeState::Clean,
            created_minutes_ago: 60 * 30,
            updated_minutes_ago: 60 * 6,
            commits: &[("fix(config): reject a zero probe interval", SAM)],
            ..Spec::open(136, "fix(config): reject a zero probe interval", SAM)
        },
        Spec {
            body: "WIP: a sparkline of the last hour's latency next to each target.\n\n\
                   Still need to pick colours that work in dark mode.",
            head_ref: "priya/latency-chart",
            is_draft: true,
            labels: &["web"],
            review_decision: None,
            created_minutes_ago: 60 * 47,
            updated_minutes_ago: 60 * 9,
            commits: &[(
                "feat(web): show a latency sparkline on the status page",
                PRIYA,
            )],
            ..Spec::open(
                135,
                "feat(web): show a latency sparkline on the status page",
                PRIYA,
            )
        },
        Spec {
            body: "Adds `beacon --json`, which prints one JSON object per target so the output \
                   can go straight into `jq` or a log shipper.",
            head_ref: "tomas/json-output",
            labels: &["enhancement"],
            review_decision: Some(ReviewDecision::ChangesRequested),
            merge_state: MergeState::Dirty,
            created_minutes_ago: 60 * 50,
            updated_minutes_ago: 60 * 2 + 10,
            commits: &[("feat(report): add a --json output mode", TOMAS)],
            ..Spec::open(134, "feat(report): add a --json output mode", TOMAS)
        },
        Spec {
            body: "An idea for a TOML config format. Not sure we want the extra dependency.",
            head_ref: "priya/toml-config",
            state: PullRequestState::Closed,
            labels: &["config"],
            review_decision: None,
            merge_state: MergeState::Unknown,
            created_minutes_ago: 60 * 24 * 6,
            updated_minutes_ago: 60 * 24 * 3,
            commits: &[("feat(config): sketch a toml config format", PRIYA)],
            ..Spec::open(132, "feat(config): sketch a toml config format", PRIYA)
        },
        Spec {
            body: "A five-line quickstart at the top of the readme.",
            head_ref: "sam/readme-quickstart",
            state: PullRequestState::Merged,
            labels: &["docs"],
            review_decision: Some(ReviewDecision::Approved),
            merge_state: MergeState::Unknown,
            created_minutes_ago: 60 * 24 * 4,
            updated_minutes_ago: 60 * 24 * 2,
            commits: &[("chore: add a quickstart to the readme", SAM)],
            ..Spec::open(131, "chore: add a quickstart to the readme", SAM)
        },
    ]
}

fn reviews(number: u64, ago: &impl Fn(i64) -> DateTime<Utc>) -> Vec<PullRequestReview> {
    let review = |id: &str, author: &str, state, body: &str, minutes_ago| PullRequestReview {
        id: id.to_string(),
        node_id: Some(format!("demo-review-{id}")),
        author: author.to_string(),
        author_avatar_url: None,
        state,
        body: (!body.is_empty()).then(|| body.to_string()),
        submitted_at: Some(ago(minutes_ago)),
    };
    use PullRequestReviewState::{Approved, ChangesRequested, Commented};
    match number {
        141 => vec![
            review(
                "141-1",
                DEVON,
                Commented,
                "Took a first pass, a few questions inline.",
                60 * 3,
            ),
            review(
                "141-2",
                SAM,
                Approved,
                "The backoff test reads nicely. Ship it once Devon's happy.",
                50,
            ),
        ],
        138 => vec![review(
            "138-1",
            PRIYA,
            Approved,
            "LGTM. The 404 for unknown targets is a nice touch.",
            60 * 3,
        )],
        137 => vec![
            review("137-1", PRIYA, Approved, "", 60 * 4),
            review(
                "137-2",
                LENA,
                Approved,
                "Ring buffer size feels right for now.",
                60 * 2,
            ),
        ],
        136 => vec![
            review("136-1", VIEWER, Approved, "Good catch, thanks!", 60 * 7),
            review("136-2", DEVON, Approved, "", 60 * 6),
        ],
        134 => vec![review(
            "134-1",
            VIEWER,
            ChangesRequested,
            "Great to have `--json`! Two things before it goes in: the escaping misses control \
             characters (see inline), and this needs a rebase, since main now prints the status \
             in capitals.",
            60 * 3,
        )],
        131 => vec![review("131-1", VIEWER, Approved, "", 60 * 24 * 2 + 30)],
        _ => Vec::new(),
    }
}

fn comments(number: u64, ago: &impl Fn(i64) -> DateTime<Utc>) -> Vec<PullRequestComment> {
    let comment = |id: &str, author: &str, body: &str, minutes_ago| PullRequestComment {
        id: format!("demo-comment-{id}"),
        author: author.to_string(),
        author_avatar_url: None,
        body: body.to_string(),
        created_at: ago(minutes_ago),
        updated_at: None,
    };
    match number {
        141 => vec![comment(
            "141-1",
            PRIYA,
            "Ran this against the staging targets overnight, no false DOWNs anymore 🎉",
            60 * 2,
        )],
        140 => vec![
            comment(
                "140-1",
                DEVON,
                "@jordan-lee does the message format match what the old script posted to #ops-alerts?",
                60,
            ),
            comment(
                "140-2",
                DEVON,
                "The failing test is the emoji change, fixing the fixture now.",
                58,
            ),
        ],
        134 => vec![comment(
            "134-1",
            TOMAS,
            "Will do, rebasing now.",
            60 * 2 + 10,
        )],
        132 => vec![comment(
            "132-1",
            PRIYA,
            "Closing this, we'll stick with the plain format for now.",
            60 * 24 * 3,
        )],
        _ => Vec::new(),
    }
}

/// Author, review id, body, minutes ago and reactions of one review comment.
type ThreadComment<'a> = (&'a str, Option<&'a str>, &'a str, i64, Vec<ReviewReaction>);

fn threads(number: u64, ago: &impl Fn(i64) -> DateTime<Utc>) -> Vec<ReviewThread> {
    let thread =
        |id: &str, path: &str, line: u32, state: ReviewThreadState, comments: &[ThreadComment]| {
            ReviewThread {
                id: format!("demo-thread-{id}"),
                path: path.to_string(),
                range: Some(ReviewCommentRange {
                    path: path.to_string(),
                    line,
                    side: ReviewSide::Right,
                    start_line: None,
                    start_side: None,
                }),
                state,
                is_outdated: false,
                comments_complete: true,
                comments: comments
                    .iter()
                    .enumerate()
                    .map(
                        |(index, (author, review_id, body, minutes_ago, reactions))| {
                            let viewer_did_author = *author == VIEWER;
                            ReviewComment {
                                id: format!("demo-thread-{id}-{index}"),
                                url: None,
                                pull_request_review_id: review_id.map(str::to_string),
                                pull_request_review_node_id: review_id
                                    .map(|review_id| format!("demo-review-{review_id}")),
                                author: author.to_string(),
                                author_avatar_url: None,
                                body: body.to_string(),
                                created_at: ago(*minutes_ago),
                                updated_at: None,
                                position: Some(ReviewCommentPosition {
                                    path: path.to_string(),
                                    line: Some(line),
                                    original_line: Some(line),
                                    side: ReviewSide::Right,
                                }),
                                viewer_did_author,
                                viewer_can_update: viewer_did_author,
                                viewer_can_delete: viewer_did_author,
                                viewer_can_react: true,
                                reactions: reactions.clone(),
                            }
                        },
                    )
                    .collect(),
            }
        };
    let reaction = |content, count, viewer_has_reacted| ReviewReaction {
        content,
        count,
        viewer_has_reacted,
    };
    use ReviewThreadState::{Resolved, Unresolved};
    match number {
        141 => vec![
            thread(
                "141-retry",
                "src/retry.rs",
                16,
                Resolved,
                &[
                    (
                        DEVON,
                        Some("141-1"),
                        "Should `max_delay` follow the probe interval instead of a fixed 5s? \
                         With `interval 2` a retry could wait longer than a whole round.",
                        60 * 3,
                        Vec::new(),
                    ),
                    (
                        LENA,
                        None,
                        "Good call. `config::parse` now caps it at the interval, see \
                         `caps_the_retry_delay_at_the_interval`.",
                        60 * 2 + 20,
                        vec![reaction(ReactionContent::ThumbsUp, 1, false)],
                    ),
                ],
            ),
            thread(
                "141-probe",
                "src/probe.rs",
                34,
                Unresolved,
                &[
                    (
                        SAM,
                        Some("141-2"),
                        "This sleeps on the main loop, so one flaky target delays every other \
                         probe in the round. Fine for now, but should we probe targets in parallel?",
                        55,
                        Vec::new(),
                    ),
                    (
                        LENA,
                        None,
                        "Agreed. I'd rather keep this PR small, so I'll do parallel probes as a \
                         follow-up.",
                        25,
                        vec![
                            reaction(ReactionContent::ThumbsUp, 2, false),
                            reaction(ReactionContent::Rocket, 1, false),
                        ],
                    ),
                ],
            ),
            thread(
                "141-config",
                "src/config.rs",
                63,
                Unresolved,
                &[(
                    DEVON,
                    Some("141-1"),
                    "nit: everything else here is in seconds apart from `timeout_ms`. Could we \
                     accept a unit suffix like `250ms` instead of adding more `_ms` keys?",
                    60 * 3,
                    Vec::new(),
                )],
            ),
        ],
        134 => vec![thread(
            "134-escape",
            "src/report.rs",
            47,
            Unresolved,
            &[(
                VIEWER,
                Some("134-1"),
                "This misses control characters: a down reason with a newline in it gives \
                 invalid JSON. Could we use `serde_json` here instead of escaping by hand?",
                60 * 3,
                Vec::new(),
            )],
        )],
        _ => Vec::new(),
    }
}

fn notifications(ago: &impl Fn(i64) -> DateTime<Utc>) -> Vec<NotificationThread> {
    let notification =
        |id: &str, reason, number, title: &str, minutes_ago, unread| NotificationThread {
            id: format!("demo-notification-{id}"),
            reason,
            repo: repository(),
            subject: NotificationSubject::PullRequest(number),
            title: title.to_string(),
            updated_at: ago(minutes_ago),
            unread,
        };
    vec![
        notification(
            "1",
            NotificationReason::ReviewRequested,
            141,
            "feat(probe): retry failed probes with exponential backoff",
            25,
            true,
        ),
        notification(
            "2",
            NotificationReason::Mention,
            140,
            "feat(alerts): format slack messages when a target changes state",
            58,
            true,
        ),
        notification(
            "3",
            NotificationReason::Comment,
            134,
            "feat(report): add a --json output mode",
            60 * 2 + 10,
            true,
        ),
        notification(
            "4",
            NotificationReason::Author,
            138,
            "feat(history): serve recent results over http",
            60 * 3,
            false,
        ),
        notification(
            "5",
            NotificationReason::StateChange,
            131,
            "chore: add a quickstart to the readme",
            60 * 24 * 2,
            false,
        ),
    ]
}

#[allow(clippy::too_many_arguments, reason = "only builds fixed demo data")]
fn workflow_run(
    id: u64,
    run_number: u64,
    ci: Ci,
    head_branch: &str,
    head_sha: &str,
    event: &str,
    actor: &str,
    created_at: DateTime<Utc>,
) -> WorkflowRun {
    let (status, conclusion, duration) = match ci {
        Ci::Passed => (CheckStatus::Completed, Some(CheckConclusion::Success), 29),
        Ci::Failed => (CheckStatus::Completed, Some(CheckConclusion::Failure), 23),
        Ci::Running => (CheckStatus::InProgress, None, 0),
    };
    WorkflowRun {
        id,
        workflow_id: Some(CI_WORKFLOW_ID),
        name: "CI".to_string(),
        workflow_name: Some("CI".to_string()),
        status,
        conclusion,
        head_branch: head_branch.to_string(),
        head_sha: head_sha.to_string(),
        event: event.to_string(),
        url: format!("https://api.github.com/repos/beacon-dev/beacon/actions/runs/{id}"),
        html_url: format!("https://github.com/beacon-dev/beacon/actions/runs/{id}"),
        created_at,
        updated_at: created_at + TimeDelta::seconds(duration),
        run_number: Some(run_number),
        run_attempt: Some(1),
        actor_login: Some(actor.to_string()),
        run_started_at: Some(created_at),
    }
}

fn ci_outcome(run: &WorkflowRun) -> Ci {
    match run.conclusion {
        _ if run.status != CheckStatus::Completed => Ci::Running,
        Some(CheckConclusion::Success) => Ci::Passed,
        _ => Ci::Failed,
    }
}

fn check_runs(run: &WorkflowRun) -> Vec<CheckRun> {
    workflow_jobs(run)
        .into_iter()
        .map(|job| CheckRun {
            id: Some(job.id),
            name: job.name,
            status: job.status,
            conclusion: job.conclusion,
            details_url: Some(format!("{}/job/{}", run.html_url, job.id)),
            html_url: Some(format!("{}/job/{}", run.html_url, job.id)),
            started_at: job.steps.first().and_then(|step| step.started_at),
            completed_at: job.steps.last().and_then(|step| step.completed_at),
        })
        .collect()
}

/// Steps of each job as `(number, name, started, completed)`, from the demo project's real
/// CI runs, so that the log lines fall within their steps.
type StepTimes = &'static [(u32, &'static str, &'static str, &'static str)];

const FAILED_RUN_JOBS: [(&str, StepTimes); 3] = [
    (
        "build",
        &[
            (1, "Set up job", "12:56:39", "12:56:40"),
            (2, "Run actions/checkout@v4", "12:56:40", "12:56:41"),
            (3, "Build", "12:56:41", "12:57:00"),
            (6, "Post Run actions/checkout@v4", "12:57:00", "12:57:00"),
            (7, "Complete job", "12:57:00", "12:57:00"),
        ],
    ),
    (
        "test",
        &[
            (1, "Set up job", "12:56:39", "12:56:39"),
            (2, "Run actions/checkout@v4", "12:56:39", "12:56:40"),
            (3, "Run tests", "12:56:40", "12:56:55"),
            (6, "Post Run actions/checkout@v4", "12:56:55", "12:56:55"),
            (7, "Complete job", "12:56:55", "12:56:55"),
        ],
    ),
    (
        "lint",
        &[
            (1, "Set up job", "12:56:39", "12:56:39"),
            (2, "Run actions/checkout@v4", "12:56:39", "12:56:40"),
            (3, "Check formatting", "12:56:40", "12:56:43"),
            (4, "Clippy", "12:56:43", "12:56:49"),
            (8, "Post Run actions/checkout@v4", "12:56:49", "12:56:49"),
            (9, "Complete job", "12:56:50", "12:56:50"),
        ],
    ),
];

const PASSED_RUN_JOBS: [(&str, StepTimes); 3] = [
    (
        "build",
        &[
            (1, "Set up job", "12:57:10", "12:57:11"),
            (2, "Run actions/checkout@v4", "12:57:11", "12:57:12"),
            (3, "Build", "12:57:12", "12:57:36"),
            (6, "Post Run actions/checkout@v4", "12:57:36", "12:57:36"),
            (7, "Complete job", "12:57:36", "12:57:36"),
        ],
    ),
    (
        "test",
        &[
            (1, "Set up job", "12:57:09", "12:57:10"),
            (2, "Run actions/checkout@v4", "12:57:10", "12:57:11"),
            (3, "Run tests", "12:57:11", "12:57:34"),
            (6, "Post Run actions/checkout@v4", "12:57:34", "12:57:34"),
            (7, "Complete job", "12:57:34", "12:57:34"),
        ],
    ),
    (
        "lint",
        &[
            (1, "Set up job", "12:57:09", "12:57:10"),
            (2, "Run actions/checkout@v4", "12:57:10", "12:57:11"),
            (3, "Check formatting", "12:57:11", "12:57:11"),
            (4, "Clippy", "12:57:11", "12:57:22"),
            (8, "Post Run actions/checkout@v4", "12:57:22", "12:57:22"),
            (9, "Complete job", "12:57:22", "12:57:22"),
        ],
    ),
];

/// A running run's test job has started its tests and not finished them.
const RUNNING_TESTS_FROM: &str = "12:57:11";
const RUNNING_LOG_UNTIL: &str = "2026-12-18T12:57:20";
const FAILED_STEP: &str = "Run tests";

pub(super) fn workflow_jobs(run: &WorkflowRun) -> Vec<WorkflowJob> {
    let ci = ci_outcome(run);
    let jobs = if ci == Ci::Failed {
        FAILED_RUN_JOBS
    } else {
        PASSED_RUN_JOBS
    };
    jobs.iter()
        .enumerate()
        .map(|(index, (name, steps))| {
            let running = ci == Ci::Running && *name == "test";
            let failed = ci == Ci::Failed && *name == "test";
            let steps = steps
                .iter()
                .map(|(number, step, started, completed)| {
                    let not_started = running && *started > RUNNING_TESTS_FROM;
                    let in_progress = running && *step == FAILED_STEP;
                    let (status, conclusion) = if not_started {
                        (CheckStatus::Queued, None)
                    } else if in_progress {
                        (CheckStatus::InProgress, None)
                    } else if failed && *step == FAILED_STEP {
                        (CheckStatus::Completed, Some(CheckConclusion::Failure))
                    } else {
                        (CheckStatus::Completed, Some(CheckConclusion::Success))
                    };
                    WorkflowStep {
                        name: step.to_string(),
                        number: *number,
                        status,
                        conclusion,
                        started_at: (!not_started).then(|| log_time(started)).flatten(),
                        completed_at: (status == CheckStatus::Completed)
                            .then(|| log_time(completed))
                            .flatten(),
                    }
                })
                .collect::<Vec<_>>();
            let (status, conclusion) = if running {
                (CheckStatus::InProgress, None)
            } else if failed {
                (CheckStatus::Completed, Some(CheckConclusion::Failure))
            } else {
                (CheckStatus::Completed, Some(CheckConclusion::Success))
            };
            WorkflowJob {
                id: run.id * 10 + index as u64,
                name: name.to_string(),
                status,
                conclusion,
                steps,
            }
        })
        .collect()
}

/// The run's log as extracted from GitHub's log archive: `job\tstep\tline` rows.
pub(super) fn workflow_log(run: &WorkflowRun) -> String {
    match ci_outcome(run) {
        Ci::Passed => include_str!("ci-pass.log").to_string(),
        Ci::Failed => include_str!("ci-fail.log").to_string(),
        Ci::Running => include_str!("ci-pass.log")
            .lines()
            .filter(|line| {
                let mut columns = line.splitn(3, '\t');
                let job = columns.next().unwrap_or_default();
                let text = columns.nth(1).unwrap_or_default();
                job != "test" || text.get(..RUNNING_LOG_UNTIL.len()) < Some(RUNNING_LOG_UNTIL)
            })
            .flat_map(|line| [line, "\n"])
            .collect(),
    }
}

fn log_time(time: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(&format!("2026-12-18T{time}Z"))
        .ok()
        .map(|time| time.to_utc())
}

fn person(login: &str) -> PullRequestPerson {
    PullRequestPerson {
        login: login.to_string(),
        avatar_url: None,
    }
}

fn label(name: &str) -> Label {
    Label {
        name: name.to_string(),
        color: LABELS
            .iter()
            .find(|(label, _)| *label == name)
            .map(|(_, color)| color.to_string()),
    }
}

/// A stable commit id for `seed`, so links and caches see the same commit on every launch.
fn fake_sha(seed: u64) -> String {
    let mut state = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut sha = String::with_capacity(48);
    for _ in 0..3 {
        state = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        state = (state ^ (state >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        sha.push_str(&format!("{:016x}", state ^ (state >> 31)));
    }
    sha.truncate(40);
    sha
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pull_request_has_its_files_and_a_consistent_ci_state() {
        let data = DemoData::new(Utc::now());

        assert_eq!(data.pull_requests.len(), specs().len());
        for demo in &data.pull_requests {
            assert!(
                !demo.files.is_empty(),
                "#{} has no files",
                demo.pull_request.number
            );
            assert!(demo.commit_files.contains_key(&demo.pull_request.head_sha));
            assert_eq!(
                demo.pull_request.checks_summary,
                checks_summary_from_runs(&demo.check_runs)
            );
        }
    }

    #[test]
    fn the_failed_run_log_shows_the_failing_test() {
        let data = DemoData::new(Utc::now());
        let failed = data
            .workflow_runs
            .iter()
            .find(|run| run.conclusion == Some(CheckConclusion::Failure))
            .expect("a failed demo run");

        assert!(workflow_log(failed).contains("test result: FAILED"));
    }
}
