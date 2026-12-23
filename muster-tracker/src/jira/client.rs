use std::{collections::HashMap, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::DateTime;
use muster_domain::{
    coordination::{
        CommentId, IssueKey, IssueReference, JiraSite, NewComment, SoughtComments, TeamKey,
        TrackedIssue, TrackerFailure, TrackerIssueId, TrackerToken,
    },
    port::IssueTracker,
    value::EpochSeconds,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    answer::{JiraAnswer, NOT_FOUND},
    document::comment_document,
    project_type::InternalProjectType,
};
use crate::{
    described_issue::{DescribedIssue, ODD_ISSUE},
    http::{HttpClient, RawAnswer},
};

/// The most bytes read of an answer: a page of the longest comments.
const ANSWER_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Where a site's API answers, under its address.
const API: &str = "rest/api/3";
/// The property of a comment that holds muster's own id of it.
const PROPERTY: &str = "muster";
/// How many comments are looked through at a time.
const COMMENT_PAGE: usize = 50;
/// The most pages looked through, past any number of comments an issue holds.
const COMMENT_PAGES_MAX: usize = 200;
/// What parts the email from the token in what the token command prints.
const EMAIL_END: char = ':';
/// Parts a site from the number it knows an issue by, in the id muster keeps:
/// each site numbers its own issues, so the number alone names several.
const SITE_END: char = '/';
/// Who the token belongs to, which only a good token is told.
const MYSELF: &str = "myself";
/// The permission to add comments.
const ADD_COMMENTS: &str = "ADD_COMMENTS";
/// How Jira writes when a comment was created.
const CREATED_FORMAT: &str = "%Y-%m-%dT%H:%M:%S%.f%z";
/// How far this machine's clock may be from Jira's.
const CLOCK_MARGIN: Duration = Duration::from_secs(24 * 60 * 60);
/// Why an issue of a project not known to be internal is refused.
const CUSTOMERS_READ: &str = "it is in a project of a type whose customers may read the comments";
/// Why a site that does not know its own user is no answer.
const NO_SITE: &str = "no Jira answers at the site";
/// Why a token that may read an issue but not comment on it does not do.
const MAY_NOT_COMMENT: &str = "the token may not add comments in the project";
/// Why an entry waits while its issue alone takes no comment, as a closed one
/// may not.
const ISSUE_TAKES_NONE: &str = "the issue takes no comments from the token";
/// Why a token with no email does not do.
const NO_EMAIL: &str = "Jira needs the token command to print email:token";
/// Where comments are read with what was kept with them.
const COMMENTS_WITH_PROPERTIES: &str = "comment/list?expand=properties";
/// Why a comment left out of an answer is not taken for missing.
const COMMENTS_LEFT_OUT: &str = "it left comments out of its answer";
/// Why a comment was not looked for to the end.
const TOO_MANY_COMMENTS: &str = "the issue has too many comments to look through";

/// Jira Cloud, whichever the site.
pub(crate) struct Jira {
    /// What sends the requests.
    http: HttpClient,
}

/// Jira at one site.
pub(crate) struct JiraAt<'a> {
    /// What sends the requests.
    http: &'a HttpClient,
    /// The site.
    site: &'a JiraSite,
    /// Where it answers.
    address: String,
}

/// An issue as Jira describes it.
#[derive(Deserialize)]
struct IssueAnswer {
    /// Its own id.
    id: String,
    /// The key it has now.
    key: String,
    /// The fields asked for.
    fields: IssueFields,
}

/// The fields of an issue muster asks for.
#[derive(Deserialize)]
struct IssueFields {
    /// The project it is in.
    project: ProjectAnswer,
}

/// A project as Jira describes it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectAnswer {
    /// Its key.
    key: String,
    /// What it is for.
    project_type_key: String,
}

/// A page of an issue's comments.
#[derive(Deserialize)]
struct CommentPage {
    /// The comments.
    comments: Vec<CommentAnswer>,
}

/// What the token may do.
#[derive(Deserialize)]
struct PermissionsAnswer {
    /// Each permission asked about, by its key.
    permissions: HashMap<String, PermissionAnswer>,
}

/// Whether the token has a permission.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PermissionAnswer {
    /// Whether it does.
    have_permission: bool,
}

/// Comments asked for by their ids.
#[derive(Deserialize)]
struct CommentList {
    /// The comments.
    values: Vec<CommentAnswer>,
}

/// A comment as Jira describes it.
#[derive(Deserialize)]
struct CommentAnswer {
    /// Its own id, a number.
    id: String,
    /// When it was created.
    created: Option<String>,
    /// What was kept with it, when it was asked for.
    properties: Option<Vec<PropertyAnswer>>,
}

/// Something kept with a comment.
#[derive(Deserialize)]
struct PropertyAnswer {
    /// Its key.
    key: String,
    /// Its value.
    value: Value,
}

impl Default for Jira {
    fn default() -> Self {
        Self {
            http: HttpClient::new(ANSWER_MAX_BYTES),
        }
    }
}

impl Jira {
    /// Jira at `site`.
    pub(crate) fn at<'a>(&'a self, site: &'a JiraSite) -> JiraAt<'a> {
        JiraAt {
            http: &self.http,
            site,
            address: site.address(),
        }
    }
}

impl JiraAt<'_> {
    /// Where the API answers `path`.
    fn url(&self, path: &str) -> String {
        format!("{}/{API}/{path}", self.address)
    }

    /// What the API answers a read of `path`.
    ///
    /// # Errors
    /// Returns a [`TrackerFailure`], never naming the token.
    fn get<T: for<'de> Deserialize<'de>>(
        &self,
        token: &TrackerToken,
        path: &str,
    ) -> Result<T, TrackerFailure> {
        let answer = self.http.get(&self.url(path), &authorization(token)?)?;
        self.known(token, answer)?.data()
    }

    /// What the API answers `body` sent to `path`.
    ///
    /// # Errors
    /// Returns a [`TrackerFailure`], never naming the token.
    fn post<T: for<'de> Deserialize<'de>>(
        &self,
        token: &TrackerToken,
        path: &str,
        body: &Value,
    ) -> Result<T, TrackerFailure> {
        let answer = self
            .http
            .post(&self.url(path), &authorization(token)?, body)?;
        self.known(token, answer)?.data()
    }

    /// `answer`, once Jira is seen to know the token, when it finds nothing:
    /// it takes a token that expired for none at all, and then finds no issue.
    ///
    /// # Errors
    /// Returns the [`TrackerFailure`] of [`Self::recognized`].
    fn known(&self, token: &TrackerToken, answer: RawAnswer) -> Result<JiraAnswer, TrackerFailure> {
        if *answer.status() == NOT_FOUND {
            self.recognized(token)?;
        }
        Ok(JiraAnswer(answer))
    }

    /// Nothing, once Jira says whose the token is, which it tells no
    /// anonymous user.
    ///
    /// # Errors
    /// Returns [`TrackerFailure::TokenRejected`] when it knows no such token,
    /// or why it cannot say.
    fn recognized(&self, token: &TrackerToken) -> Result<(), TrackerFailure> {
        let myself = self.http.get(&self.url(MYSELF), &authorization(token)?)?;
        if *myself.status() == NOT_FOUND {
            return Err(TrackerFailure::Unanswered(NO_SITE.to_string()));
        }
        JiraAnswer(myself).done()
    }

    /// Whether the token may add comments to what `place`, a query argument,
    /// names.
    ///
    /// # Errors
    /// Returns a [`TrackerFailure`] when Jira cannot say.
    fn may_comment(&self, token: &TrackerToken, place: &str) -> Result<bool, TrackerFailure> {
        let answer: PermissionsAnswer = self.get(
            token,
            &format!("mypermissions?{place}&permissions={ADD_COMMENTS}"),
        )?;
        Ok(answer
            .permissions
            .get(ADD_COMMENTS)
            .is_some_and(|permission| permission.have_permission))
    }

    /// What `failure` to comment on the issue numbered `issue` means, as Jira
    /// does not say apart what the token may not do from what is wrong with
    /// the comment. An issue that alone takes no comment holds back only its
    /// own entries.
    ///
    /// # Errors
    /// Returns a [`TrackerFailure`] when Jira cannot say.
    fn explained(
        &self,
        token: &TrackerToken,
        issue: &str,
        failure: TrackerFailure,
    ) -> Result<TrackerFailure, TrackerFailure> {
        if self.may_comment(token, &format!("issueId={issue}"))? {
            return Ok(failure);
        }
        let project = self
            .get::<IssueAnswer>(token, &issue_path(issue))?
            .fields
            .project;
        let key = TeamKey::try_new(project.key)
            .map_err(|_| TrackerFailure::Refused(ODD_ISSUE.to_string()))?;
        if self.may_comment(token, &format!("projectKey={key}"))? {
            Ok(TrackerFailure::Unanswered(ISSUE_TAKES_NONE.to_string()))
        } else {
            Ok(TrackerFailure::NotAllowed(MAY_NOT_COMMENT.to_string()))
        }
    }

    /// Whether one of `comments` was posted by muster as one of `sought`.
    ///
    /// # Errors
    /// Returns a [`TrackerFailure`] when Jira cannot say.
    fn holds(
        &self,
        token: &TrackerToken,
        comments: &[CommentAnswer],
        sought: &SoughtComments,
    ) -> Result<bool, TrackerFailure> {
        let ids: Vec<u64> = comments
            .iter()
            .filter_map(|comment| comment.id.parse().ok())
            .collect();
        let list: CommentList =
            self.post(token, COMMENTS_WITH_PROPERTIES, &json!({ "ids": ids }))?;
        if list.values.len() < comments.len() {
            return Err(TrackerFailure::Unanswered(COMMENTS_LEFT_OUT.to_string()));
        }
        Ok(list
            .values
            .iter()
            .flat_map(|comment| comment.properties.iter().flatten())
            .filter(|property| property.key == PROPERTY)
            .any(|property| {
                sought
                    .ids()
                    .iter()
                    .any(|id| property.value == property_value(id))
            }))
    }

    /// `answer` as an issue of this site.
    ///
    /// # Errors
    /// Returns [`TrackerFailure::Refused`] for an issue whose comments
    /// customers may read, or one out of form.
    fn tracked(&self, answer: IssueAnswer) -> Result<TrackedIssue, TrackerFailure> {
        let project = answer.fields.project;
        if project
            .project_type_key
            .parse::<InternalProjectType>()
            .is_err()
        {
            return Err(TrackerFailure::Refused(CUSTOMERS_READ.to_string()));
        }
        let key = IssueKey::try_new(answer.key)
            .map_err(|_| TrackerFailure::Refused(ODD_ISSUE.to_string()))?;
        DescribedIssue::builder()
            .id(format!("{}{SITE_END}{}", self.site, answer.id))
            .url(format!("{}/browse/{key}", self.site.address()))
            .team(project.key)
            .build()
            .try_into()
    }

    /// The number this site knows the issue `id` by.
    ///
    /// # Errors
    /// Returns [`TrackerFailure::Refused`] for an id of another site, or one
    /// that could name another path.
    fn number<'b>(&self, id: &'b TrackerIssueId) -> Result<&'b str, TrackerFailure> {
        id.as_ref()
            .strip_prefix(self.site.as_ref())
            .and_then(|rest| rest.strip_prefix(SITE_END))
            .filter(|number| {
                !number.is_empty() && number.chars().all(|digit| digit.is_ascii_digit())
            })
            .ok_or_else(|| TrackerFailure::Refused(ODD_ISSUE.to_string()))
    }
}

impl CommentAnswer {
    /// Whether it was surely created before `moment`. One that does not say
    /// when was not.
    fn is_before(&self, moment: EpochSeconds) -> bool {
        self.created
            .as_deref()
            .and_then(|created| DateTime::parse_from_str(created, CREATED_FORMAT).ok())
            .and_then(|created| u64::try_from(created.timestamp()).ok())
            .is_some_and(|created| EpochSeconds::new(created) < moment.before(CLOCK_MARGIN))
    }
}

/// What `token`, an email and an API token, authorizes a request with.
///
/// # Errors
/// Returns [`TrackerFailure::OddToken`] when it holds no email.
fn authorization(token: &TrackerToken) -> Result<String, TrackerFailure> {
    token
        .as_ref()
        .split_once(EMAIL_END)
        .filter(|(email, secret)| !email.is_empty() && !secret.is_empty())
        .map(|_| format!("Basic {}", STANDARD.encode(token.as_ref())))
        .ok_or_else(|| TrackerFailure::OddToken(NO_EMAIL.to_string()))
}

/// Where the issue `issue`, a key or a number, answers with its project.
fn issue_path(issue: &str) -> String {
    format!("issue/{issue}?fields=project")
}

/// What the property of the comment muster knows as `id` holds.
fn property_value(id: &CommentId) -> Value {
    json!({ "id": id.as_ref() })
}

impl IssueTracker for JiraAt<'_> {
    fn issue(
        &self,
        token: &TrackerToken,
        reference: IssueReference<'_>,
    ) -> Result<TrackedIssue, TrackerFailure> {
        let issue = match reference {
            IssueReference::Key(key) => key.as_ref(),
            IssueReference::Id(id) => self.number(id)?,
        };
        self.tracked(self.get(token, &issue_path(issue))?)
    }

    /// Jira gives a comment its own id, so muster's goes with it as a
    /// property. Whose the token is is asked first, since a project anyone may
    /// comment in would take the comment of an expired token as anonymous.
    fn comment(&self, token: &TrackerToken, comment: &NewComment) -> Result<(), TrackerFailure> {
        let issue = self.number(comment.issue_id())?;
        let body = json!({
            "body": comment_document(comment.entry()),
            "properties": [{ "key": PROPERTY, "value": property_value(comment.id()) }],
        });
        self.recognized(token)?;
        match self.post::<CommentAnswer>(token, &format!("issue/{issue}/comment"), &body) {
            Ok(_) => Ok(()),
            Err(failure @ (TrackerFailure::Refused(_) | TrackerFailure::NotAllowed(_))) => {
                Err(self.explained(token, issue, failure)?)
            },
            Err(failure) => Err(failure),
        }
    }

    /// Looks through the issue's comments, newest first, back to the first
    /// made before the entry was recorded. Each page starts with the last
    /// comment of the one before; when it does not hold it, comments were
    /// deleted meanwhile and one may have been passed over, so the search
    /// starts again.
    fn has_any(
        &self,
        token: &TrackerToken,
        sought: &SoughtComments,
    ) -> Result<bool, TrackerFailure> {
        let issue = self.number(sought.issue())?;
        let mut start = 0;
        let mut last: Option<String> = None;
        for _ in 0..COMMENT_PAGES_MAX {
            let page: CommentPage = self.get(
                token,
                &format!(
                    "issue/{issue}/comment?orderBy=-created&maxResults={COMMENT_PAGE}&startAt={start}"
                ),
            )?;
            let before = last.take();
            if let Some(before) = &before
                && !page.comments.iter().any(|comment| comment.id == *before)
            {
                start = 0;
                continue;
            }
            let Some(oldest) = page.comments.last() else {
                return Ok(false);
            };
            if self.holds(token, &page.comments, sought)? {
                return Ok(true);
            }
            let is_end = before.is_some() && page.comments.len() == 1;
            if is_end || oldest.is_before(*sought.since()) {
                return Ok(false);
            }
            start += page.comments.len() - 1;
            last = Some(oldest.id.clone());
        }
        Err(TrackerFailure::Unanswered(TOO_MANY_COMMENTS.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use muster_domain::{coordination::testing::decision, value::ProjectRoot};

    use super::*;
    use crate::fake_server::{FakeAnswer, FakeServer};

    /// What the token command prints.
    const TOKEN: &str = "ana@example.com:secret";
    /// When the entry looked for was recorded, 2026-01-01.
    const RECORDED: u64 = 1_767_225_600;
    /// A moment after it, as Jira writes one.
    const AFTER: &str = "2026-01-02T10:00:00.000+0100";
    /// A moment well before it.
    const BEFORE: &str = "2025-12-01T10:00:00.000+0100";

    /// Jira as a stand-in plays it.
    struct Fixture {
        /// The stand-in.
        server: FakeServer,
        /// What asks it.
        jira: Jira,
        /// The site it plays.
        site: JiraSite,
    }

    impl Fixture {
        /// A stand-in that gives each request in turn one of `answers`.
        fn answering(answers: &[FakeAnswer]) -> Self {
            Self {
                server: FakeServer::answering_each(answers),
                jira: Jira {
                    http: HttpClient::loopback(ANSWER_MAX_BYTES),
                },
                site: JiraSite::try_new("acme.atlassian.net").unwrap(),
            }
        }

        /// What asks the stand-in.
        fn jira(&self) -> JiraAt<'_> {
            JiraAt {
                address: self.server.endpoint(),
                ..self.jira.at(&self.site)
            }
        }

        /// What it says of `SHOP-1`.
        fn issue(&self) -> Result<TrackedIssue, TrackerFailure> {
            let key = IssueKey::try_new("SHOP-1").unwrap();
            self.jira().issue(&token(TOKEN), IssueReference::Key(&key))
        }

        /// Whether it holds the comment `id`.
        fn has(&self, id: &CommentId) -> Result<bool, TrackerFailure> {
            self.jira().has_any(&token(TOKEN), &sought(id))
        }

        /// How posting a comment goes.
        fn post(&self) -> Result<(), TrackerFailure> {
            self.jira().comment(&token(TOKEN), &new_comment())
        }
    }

    /// The token `printed` reads as.
    fn token(printed: &str) -> TrackerToken {
        TrackerToken::try_new(printed).unwrap()
    }

    /// The id muster keeps for the issue.
    fn issue_id() -> TrackerIssueId {
        TrackerIssueId::try_new("acme.atlassian.net/10010").unwrap()
    }

    /// The comment `id`, looked for on the issue.
    fn sought(id: &CommentId) -> SoughtComments {
        SoughtComments::builder()
            .issue(issue_id())
            .ids(vec![id.clone()])
            .since(EpochSeconds::new(RECORDED))
            .build()
    }

    /// A comment to add.
    fn new_comment() -> NewComment {
        let root = ProjectRoot::try_new(PathBuf::from("/shop")).unwrap();
        NewComment::builder()
            .id(CommentId::generate().unwrap())
            .issue_id(issue_id())
            .entry(decision(&root, "use @x"))
            .build()
    }

    /// An issue of a project of the type `kind`, as Jira answers it.
    fn issue_of(kind: &str) -> FakeAnswer {
        let issue = json!({ "id": "10010", "key": "SHOP-2", "fields": {
            "project": { "key": "SHOP", "projectTypeKey": kind }
        } });
        FakeAnswer::new(200, issue.to_string())
    }

    /// A page holding the comments `ids`, each created at `created`.
    fn page(ids: &[&str], created: &str) -> FakeAnswer {
        let comments: Vec<Value> = ids
            .iter()
            .map(|id| json!({ "id": id, "created": created }))
            .collect();
        FakeAnswer::new(200, json!({ "comments": comments }).to_string())
    }

    /// A page of an issue with no comment.
    fn empty_page() -> FakeAnswer {
        FakeAnswer::new(200, r#"{"comments":[]}"#)
    }

    /// The comment `id`, posted by muster as `known`, as a list answers it.
    fn posted(id: &str, known: &CommentId) -> Value {
        json!({ "id": id, "properties": [
            { "key": PROPERTY, "value": { "id": known.as_ref() } }
        ] })
    }

    /// The comment `id`, which muster did not post, as a list answers it.
    fn other(id: &str) -> Value {
        json!({ "id": id, "properties": [] })
    }

    /// The answer listing `comments`.
    fn listed(comments: &[Value]) -> FakeAnswer {
        FakeAnswer::new(200, json!({ "values": comments }).to_string())
    }

    /// Whose the token is, as Jira answers it.
    fn myself() -> FakeAnswer {
        FakeAnswer::new(200, r#"{"accountId":"1"}"#)
    }

    /// Whether the token may comment, as Jira answers it.
    fn permission(held: bool) -> FakeAnswer {
        let answer = json!({ "permissions": { ADD_COMMENTS: { "havePermission": held } } });
        FakeAnswer::new(200, answer.to_string())
    }

    /// An issue is asked for with the email and token, opens under the key it
    /// has now, and is known by its site and number.
    #[test]
    fn an_issue_is_looked_up_by_its_key() {
        let fixture = Fixture::answering(&[issue_of("software")]);
        let issue = fixture.issue().unwrap();
        assert_eq!(*issue.found().id(), issue_id());
        assert_eq!(
            issue.found().url().as_ref(),
            "https://acme.atlassian.net/browse/SHOP-2"
        );
        assert_eq!(issue.team().as_ref(), "SHOP");

        let request = fixture.server.request();
        let head = request.head();
        assert!(
            head.starts_with("GET /rest/api/3/issue/SHOP-1?fields=project "),
            "{head}"
        );
        let expected = format!("Basic {}", STANDARD.encode(TOKEN));
        assert!(head.contains(&expected), "{head}");
    }

    /// An issue whose comments customers may read is refused, as is one of a
    /// type muster does not know.
    #[test]
    fn only_an_internal_project_is_sent_to() {
        for kind in ["service_desk", "customer_service", "invented"] {
            assert_eq!(
                Fixture::answering(&[issue_of(kind)]).issue(),
                Err(TrackerFailure::Refused(CUSTOMERS_READ.to_string())),
                "{kind}"
            );
        }
        let untyped = r#"{"id":"1","key":"SHOP-1","fields":{"project":{"key":"SHOP"}}}"#;
        assert!(
            Fixture::answering(&[FakeAnswer::new(200, untyped)])
                .issue()
                .is_err()
        );
    }

    /// An issue not found is a rejected token when Jira does not know the
    /// token, and is tried again when it does or there is no such site.
    #[test]
    fn an_expired_token_is_told_from_a_missing_issue() {
        let missing = FakeAnswer::new(404, "{}");
        let expired = Fixture::answering(&[missing.clone(), FakeAnswer::new(401, "")]);
        assert_eq!(expired.issue(), Err(TrackerFailure::TokenRejected));
        expired.server.request();
        let asked = expired.server.request();
        assert!(asked.head().starts_with("GET /rest/api/3/myself "));

        let gone = Fixture::answering(&[missing.clone(), myself()]);
        assert!(matches!(gone.issue(), Err(TrackerFailure::Unanswered(_))));
        let no_site = Fixture::answering(&[missing.clone(), missing]);
        assert_eq!(
            no_site.issue(),
            Err(TrackerFailure::Unanswered(NO_SITE.to_string()))
        );
    }

    /// A comment carries muster's id as a property.
    #[test]
    fn a_comment_carries_its_own_id() {
        let fixture = Fixture::answering(&[myself(), FakeAnswer::new(201, r#"{"id":"7"}"#)]);
        let comment = new_comment();
        fixture.jira().comment(&token(TOKEN), &comment).unwrap();

        fixture.server.request();
        let request = fixture.server.request();
        assert!(
            request
                .head()
                .starts_with("POST /rest/api/3/issue/10010/comment ")
        );
        let body = request.body();
        assert_eq!(body["properties"][0]["key"], PROPERTY);
        assert_eq!(body["properties"][0]["value"]["id"], comment.id().as_ref());
        assert_eq!(body["body"]["content"][1]["content"][0]["text"], "use @x");
    }

    /// A success that names no comment did not come from Jira.
    #[test]
    fn a_page_in_between_adds_no_comment() {
        let fixture = Fixture::answering(&[myself(), FakeAnswer::new(200, "<html>")]);
        assert!(matches!(fixture.post(), Err(TrackerFailure::Unanswered(_))));
    }

    /// Nothing is posted with a token Jira does not know, which a public
    /// project would take as anonymous.
    #[test]
    fn an_expired_token_posts_nothing() {
        let expired = FakeAnswer::new(401, "");
        let fixture = Fixture::answering(&[expired, FakeAnswer::new(201, r#"{"id":"7"}"#)]);
        assert_eq!(fixture.post(), Err(TrackerFailure::TokenRejected));
        fixture.server.request();
        assert!(!fixture.server.was_asked());
    }

    /// A refused comment is the comment's fault when the token may comment on
    /// the issue, the issue's when it may elsewhere in the project, and the
    /// token's when it may nowhere in it.
    #[test]
    fn a_refused_comment_is_put_down_to_its_cause() {
        for status in [400, 403] {
            let refused = FakeAnswer::new(status, r#"{"errorMessages":["no"]}"#);
            let on_issue = [
                myself(),
                refused.clone(),
                permission(false),
                issue_of("software"),
                permission(true),
            ];
            assert_eq!(
                Fixture::answering(&on_issue).post(),
                Err(TrackerFailure::Unanswered(ISSUE_TAKES_NONE.to_string()))
            );
            let nowhere = [
                myself(),
                refused,
                permission(false),
                issue_of("software"),
                permission(false),
            ];
            assert_eq!(
                Fixture::answering(&nowhere).post(),
                Err(TrackerFailure::NotAllowed(MAY_NOT_COMMENT.to_string()))
            );
        }
        let refused = FakeAnswer::new(400, r#"{"errorMessages":["no"]}"#);
        let bad = Fixture::answering(&[myself(), refused, permission(true)]);
        assert_eq!(bad.post(), Err(TrackerFailure::Refused("no".to_string())));
    }

    /// A comment is looked for page after page, by muster's id alone, until
    /// no comment is left.
    #[test]
    fn a_comment_is_found_by_its_property() {
        let id = CommentId::generate().unwrap();
        let answers = [
            page(&["9", "8"], AFTER),
            listed(&[other("9"), other("8")]),
            page(&["8", "7"], AFTER),
            listed(&[other("8"), posted("7", &id)]),
            page(&["7"], AFTER),
            listed(&[posted("7", &id)]),
        ];
        let found = Fixture::answering(&answers);
        assert_eq!(found.has(&id), Ok(true));
        found.server.request();
        assert_eq!(found.server.request().body()["ids"], json!([9, 8]));
        assert!(found.server.request().head().contains("startAt=1 "));

        let another = CommentId::generate().unwrap();
        assert_eq!(Fixture::answering(&answers).has(&another), Ok(false));
        let only = [page(&["8"], AFTER), listed(&[other("8")])];
        let twice = [only.clone(), only].concat();
        assert_eq!(Fixture::answering(&twice).has(&another), Ok(false));
    }

    /// Comments deleted between two pages hide none: the search starts again.
    #[test]
    fn a_deletion_during_the_search_hides_no_comment() {
        let id = CommentId::generate().unwrap();
        let fixture = Fixture::answering(&[
            page(&["9", "8"], AFTER),
            listed(&[other("9"), other("8")]),
            page(&["6"], AFTER),
            page(&["7", "6"], AFTER),
            listed(&[posted("7", &id), other("6")]),
        ]);
        assert_eq!(fixture.has(&id), Ok(true));
    }

    /// The search ends at a comment older than the entry, so a long issue is
    /// not read whole.
    #[test]
    fn the_search_ends_before_the_entry_was_recorded() {
        let id = CommentId::generate().unwrap();
        let old = [page(&["9", "8"], BEFORE), listed(&[other("9"), other("8")])];
        assert_eq!(Fixture::answering(&old).has(&id), Ok(false));
    }

    /// A failure, or a comment left out of an answer, does not say that a
    /// comment is missing.
    #[test]
    fn a_comment_is_missing_only_when_jira_says_so() {
        let id = CommentId::generate().unwrap();
        assert_eq!(Fixture::answering(&[empty_page()]).has(&id), Ok(false));
        for (status, body) in [(404, "{}"), (503, ""), (200, "<html>")] {
            assert!(
                Fixture::answering(&[FakeAnswer::new(status, body)])
                    .has(&id)
                    .is_err(),
                "{status}"
            );
        }
        for comment in ["7", "odd"] {
            let left_out = FakeAnswer::new(200, r#"{"values":[]}"#);
            let fixture = Fixture::answering(&[page(&[comment], BEFORE), left_out]);
            assert!(fixture.has(&id).is_err(), "{comment}");
        }
        let fails = Fixture::answering(&[page(&["7"], BEFORE), FakeAnswer::new(500, "")]);
        assert!(fails.has(&id).is_err());
    }

    /// A token with no email is told apart, before anything is sent and
    /// without being repeated.
    #[test]
    fn a_token_with_no_email_sends_nothing() {
        let fixture = Fixture::answering(&[empty_page()]);
        let id = CommentId::generate().unwrap();
        for printed in ["secret", ":secret", "ana@example.com:"] {
            assert_eq!(
                fixture.jira().has_any(&token(printed), &sought(&id)),
                Err(TrackerFailure::OddToken(NO_EMAIL.to_string()))
            );
        }
        assert!(!fixture.server.was_asked());
    }

    /// An id of another site, or one that could name another path, asks
    /// nothing.
    #[test]
    fn an_issue_is_known_only_at_its_site() {
        let fixture = Fixture::answering(&[empty_page()]);
        assert_eq!(fixture.jira().number(&issue_id()), Ok("10010"));
        for odd in [
            "10010",
            "other.atlassian.net/10010",
            "acme.atlassian.net/",
            "acme.atlassian.net/1/comment",
            "acme.atlassian.net/../user",
        ] {
            let id = TrackerIssueId::try_new(odd).unwrap();
            assert!(fixture.jira().number(&id).is_err(), "{odd}");
        }
    }
}
