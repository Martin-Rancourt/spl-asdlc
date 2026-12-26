//! The GitHub client: REST for refs, files, runs and writes; GraphQL for
//! pull requests (one query carries checks, reviews and threads).

use std::collections::BTreeSet;

use base64::Engine;
use serde_json::{Value, json};
use time::OffsetDateTime;

use super::GitHub;
use super::auth::{Credentials, TokenCache, app_jwt};
use super::http::{HttpRequest, HttpResponse, Transport, UreqTransport};
use super::types::*;

const API: &str = "https://api.github.com";
const API_VERSION: &str = "2022-11-28";

/// Open PRs beyond this many make the listing unreadable.
const MAX_OPEN_PULLS: usize = 1000;
/// GitHub lists at most 3000 files of a PR.
const MAX_PULL_FILES: usize = 3000;
/// A paged list longer than this many pages is refused.
const MAX_PAGES: usize = 1000;
/// A file read out of an artifact larger than this is refused.
const MAX_ARTIFACT_FILE: u64 = 1024 * 1024;

pub struct RestGitHub {
    transport: Box<dyn Transport>,
    credentials: Credentials,
    base_url: String,
    tokens: TokenCache,
}

impl RestGitHub {
    pub fn new(credentials: Credentials) -> RestGitHub {
        RestGitHub::with_transport(credentials, Box::new(UreqTransport::default()), API)
    }

    pub fn with_transport(
        credentials: Credentials,
        transport: Box<dyn Transport>,
        base_url: &str,
    ) -> RestGitHub {
        RestGitHub {
            transport,
            credentials,
            base_url: base_url.trim_end_matches('/').to_string(),
            tokens: TokenCache::default(),
        }
    }

    // ---- plumbing ----

    fn jwt(&self) -> Result<String, String> {
        match &self.credentials {
            Credentials::App {
                app_id,
                private_key_pem,
            } => app_jwt(app_id, private_key_pem, OffsetDateTime::now_utc()),
            Credentials::Token(_) => Err("a personal token has no App JWT".into()),
        }
    }

    /// The bearer token for calls on `repo`.
    fn token(&self, repo: &RepoSlug) -> Result<String, String> {
        match &self.credentials {
            Credentials::Token(t) => Ok(t.clone()),
            Credentials::App { .. } => {
                let now = OffsetDateTime::now_utc();
                if let Some(t) = self.tokens.get(repo, now) {
                    return Ok(t);
                }
                let jwt = self.jwt()?;
                let installation = self
                    .raw(
                        "GET",
                        &format!("/repos/{repo}/installation"),
                        &jwt,
                        None,
                        None,
                    )
                    .map_err(|e| format!("the App's installation on {repo}: {e}"))?;
                let installation = expect_json(&installation, 200)
                    .map_err(|e| format!("the App is not installed on {repo} ({e})"))?;
                let id = installation["id"]
                    .as_u64()
                    .ok_or_else(|| format!("no installation id for {repo}"))?;
                let minted = self
                    .raw(
                        "POST",
                        &format!("/app/installations/{id}/access_tokens"),
                        &jwt,
                        Some(b"{}".to_vec()),
                        None,
                    )
                    .map_err(|e| format!("installation token for {repo}: {e}"))?;
                let minted = expect_json(&minted, 201)
                    .map_err(|e| format!("installation token for {repo} refused ({e})"))?;
                let token = minted["token"]
                    .as_str()
                    .ok_or_else(|| "installation token missing in GitHub's answer".to_string())?
                    .to_string();
                let expires = minted["expires_at"]
                    .as_str()
                    .and_then(Timestamp::parse)
                    .map(|t| t.0)
                    .unwrap_or(now + time::Duration::minutes(30));
                self.tokens.put(repo, token.clone(), expires);
                Ok(token)
            }
        }
    }

    fn raw(
        &self,
        method: &'static str,
        path: &str,
        bearer: &str,
        body: Option<Vec<u8>>,
        accept: Option<&str>,
    ) -> Result<HttpResponse, String> {
        let url = if path.starts_with("http") {
            // A `Link` URL: the token goes to the API host and nowhere else.
            if !path.starts_with(&format!("{}/", self.base_url)) {
                return Err(format!("refusing to send the token to {path}"));
            }
            path.to_string()
        } else {
            format!("{}{}", self.base_url, path)
        };
        let mut headers = vec![
            (
                "Accept".to_string(),
                accept.unwrap_or("application/vnd.github+json").to_string(),
            ),
            ("Authorization".to_string(), format!("Bearer {bearer}")),
            ("X-GitHub-Api-Version".to_string(), API_VERSION.to_string()),
            (
                "User-Agent".to_string(),
                concat!("spl-asdlc/", env!("CARGO_PKG_VERSION")).to_string(),
            ),
        ];
        if body.is_some() {
            headers.push(("Content-Type".to_string(), "application/json".to_string()));
        }
        self.transport.send(HttpRequest {
            method,
            url,
            headers,
            body,
        })
    }

    /// One call on a repository, authenticated, answered or refused.
    fn call(
        &self,
        repo: &RepoSlug,
        method: &'static str,
        path: &str,
        body: Option<Value>,
        accept: Option<&str>,
    ) -> Result<HttpResponse, (Option<u16>, String)> {
        let token = self.token(repo).map_err(|e| (None, e))?;
        let body = body.map(|b| b.to_string().into_bytes());
        let response = self
            .raw(method, path, &token, body.clone(), accept)
            .map_err(|e| (None, e))?;
        if response.status == 401 && matches!(self.credentials, Credentials::App { .. }) {
            // A revoked or re-scoped installation token: mint a new one, once.
            self.tokens.evict(repo);
            let token = self.token(repo).map_err(|e| (None, e))?;
            return self
                .raw(method, path, &token, body, accept)
                .map_err(|e| (None, e));
        }
        Ok(response)
    }

    /// GET a JSON value; 404 is `NotFound`, any other non-2xx `Unreadable`.
    fn get_json(&self, repo: &RepoSlug, what: &str, path: &str) -> Read<(Value, HttpResponse)> {
        let response = self
            .call(repo, "GET", path, None, None)
            .map_err(|(status, detail)| ReadError::Unreadable {
                what: what.to_string(),
                status,
                detail,
            })?;
        classify_read(what, response)
    }

    /// GET every page of a list (follows `Link: rel="next"`); the list may
    /// sit under `key` of each page. More than `max` items is unreadable.
    fn get_pages(
        &self,
        repo: &RepoSlug,
        what: &str,
        path: &str,
        key: Option<&str>,
        max: usize,
    ) -> Read<Vec<Value>> {
        let mut out = Vec::new();
        let mut next = Some(path.to_string());
        let mut pages = 0;
        while let Some(p) = next.take() {
            pages += 1;
            if pages > MAX_PAGES {
                return Err(ReadError::unreadable(
                    what,
                    format!("more than {MAX_PAGES} pages: the list would be cut"),
                ));
            }
            let (value, response) = self.get_json(repo, what, &p)?;
            let items = match key {
                Some(k) => value.get(k).cloned().unwrap_or(Value::Null),
                None => value,
            };
            let Value::Array(items) = items else {
                return Err(ReadError::unreadable(what, "the answer is not a list"));
            };
            out.extend(items);
            if out.len() > max {
                return Err(ReadError::unreadable(
                    what,
                    format!("more than {max} entries: the list would be cut"),
                ));
            }
            next = response.header("link").and_then(next_link);
        }
        Ok(out)
    }

    fn graphql(&self, repo: &RepoSlug, what: &str, query: &str, variables: Value) -> Read<Value> {
        self.graphql_with(repo, what, query, variables, false)
    }

    /// [`Self::graphql`], where a query of several aliases keeps the data
    /// of the others when some name nothing (`NOT_FOUND` errors, null
    /// aliases): only every error being `NOT_FOUND` is tolerated.
    fn graphql_allowing_missing(
        &self,
        repo: &RepoSlug,
        what: &str,
        query: &str,
        variables: Value,
    ) -> Read<Value> {
        self.graphql_with(repo, what, query, variables, true)
    }

    fn graphql_with(
        &self,
        repo: &RepoSlug,
        what: &str,
        query: &str,
        variables: Value,
        allow_missing: bool,
    ) -> Read<Value> {
        let response = self
            .call(
                repo,
                "POST",
                "/graphql",
                Some(json!({"query": query, "variables": variables})),
                None,
            )
            .map_err(|(status, detail)| ReadError::Unreadable {
                what: what.to_string(),
                status,
                detail,
            })?;
        let (value, _) = classify_read(what, response)?;
        if let Some(errors) = value.get("errors").and_then(Value::as_array) {
            if !errors.is_empty() {
                let not_found = errors
                    .iter()
                    .all(|e| e.get("type").and_then(Value::as_str) == Some("NOT_FOUND"));
                let detail = errors
                    .iter()
                    .filter_map(|e| e.get("message").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("; ");
                let data = value.get("data").filter(|d| !d.is_null());
                if let (true, true, Some(data)) = (allow_missing, not_found, data) {
                    return Ok(data.clone());
                }
                return Err(if not_found {
                    ReadError::NotFound {
                        what: what.to_string(),
                    }
                } else {
                    ReadError::unreadable(what, clip(&detail))
                });
            }
        }
        value
            .get("data")
            .cloned()
            .filter(|d| !d.is_null())
            .ok_or_else(|| ReadError::unreadable(what, "GraphQL answered no data"))
    }

    fn write(
        &self,
        repo: &RepoSlug,
        what: &str,
        method: &'static str,
        path: &str,
        body: Option<Value>,
        expect: &[u16],
    ) -> Write<Value> {
        let response = self
            .call(repo, method, path, body, None)
            .map_err(|(status, detail)| WriteError {
                what: what.to_string(),
                status,
                detail,
            })?;
        if expect.contains(&response.status) {
            Ok(serde_json::from_slice(&response.body).unwrap_or(Value::Null))
        } else {
            Err(WriteError {
                what: what.to_string(),
                status: Some(response.status),
                detail: message_of(&response),
            })
        }
    }

    fn pull_query(states: &str, base: Option<&str>, first: u32) -> String {
        let base_arg = if base.is_some() {
            ", baseRefName: $base"
        } else {
            ""
        };
        let base_var = if base.is_some() {
            ", $base: String!"
        } else {
            ""
        };
        format!(
            "query($owner: String!, $name: String!, $cursor: String{base_var}) {{
  repository(owner: $owner, name: $name) {{
    pullRequests(states: [{states}], first: {first}, after: $cursor{base_arg}, orderBy: {{field: UPDATED_AT, direction: DESC}}) {{
      totalCount
      pageInfo {{ hasNextPage endCursor }}
      nodes {{ ...Pull }}
    }}
  }}
}}
{PULL_FRAGMENT}"
        )
    }

    /// Walk the pages of a PR connection, newest update first, handing each
    /// PR to `visit` until it answers `false`. Returns GitHub's total count.
    fn pull_pages(
        &self,
        repo: &RepoSlug,
        what: &str,
        states: &str,
        base: Option<&str>,
        first: u32,
        visit: &mut dyn FnMut(PullRequest) -> Result<bool, String>,
    ) -> Read<Option<u64>> {
        let query = Self::pull_query(states, base, first);
        let mut cursor = Value::Null;
        for _ in 0..MAX_PAGES {
            let mut vars = json!({"owner": repo.owner, "name": repo.name, "cursor": cursor});
            if let Some(b) = base {
                vars["base"] = json!(b);
            }
            let data = self.graphql(repo, what, &query, vars)?;
            let conn = &data["repository"]["pullRequests"];
            let (nodes, more) = connection(&data["repository"], "pullRequests")
                .map_err(|e| ReadError::unreadable(what, e))?;
            let total = conn["totalCount"].as_u64();
            for n in nodes {
                let pull = pull_from_gql(n).map_err(|e| ReadError::unreadable(what, e))?;
                if !visit(pull).map_err(|e| ReadError::unreadable(what, e))? {
                    return Ok(total);
                }
            }
            if !more {
                return Ok(total);
            }
            cursor = conn["pageInfo"]["endCursor"].clone();
            if !cursor.is_string() {
                return Err(ReadError::unreadable(what, "a next page without a cursor"));
            }
        }
        Err(ReadError::unreadable(
            what,
            format!("more than {MAX_PAGES} pages: the list would be cut"),
        ))
    }
}

/// Every field a tick judges a PR on. GitHub prices a GraphQL query by the
/// nodes it could return: a connection nested under the 100 review threads
/// costs 100 points per PR, a page of 50 PRs about 53 points instead of 3,
/// and the App's one installation has 5000 points an hour for every
/// repository it serves (ASDLC-5DDN). So nothing is asked under a thread.
const PULL_FRAGMENT: &str = "fragment Pull on PullRequest {
  number url title body state isDraft
  author { __typename login }
  baseRefName headRefName headRefOid isCrossRepository
  labels(first: 50) { pageInfo { hasNextPage } nodes { name } }
  mergeable mergeStateStatus additions deletions createdAt updatedAt mergedAt
  mergedBy { __typename login }
  mergeCommit { oid }
  reviews(first: 100) { pageInfo { hasNextPage } nodes { databaseId author { __typename login } state body commit { oid } submittedAt } }
  reviewThreads(first: 100) { pageInfo { hasNextPage } nodes { isResolved isOutdated path } }
  commits(last: 1) { nodes { commit { oid statusCheckRollup { contexts(first: 100) {
    pageInfo { hasNextPage }
    nodes {
      __typename
      ... on CheckRun { name status conclusion startedAt detailsUrl checkSuite { workflowRun { workflow { name } } } }
      ... on StatusContext { context state targetUrl createdAt }
    }
  } } } } }
}";

/// What the GitHub sync reads of a PR (`GitHub::sync_pulls`): what names a
/// ticket and where the PR stands. No label, review or thread: their lists
/// are asked for none (`first: 0`, which the parser reads as empty) and the
/// client marks them cut. A batch of 25 is one point and a few seconds,
/// where 100 PRs with the full fragment ran into GitHub's timeout (a 504,
/// or an answer cut mid-string).
const SYNC_FRAGMENT: &str = "fragment SyncPull on PullRequest {
  number url title body state isDraft
  author { __typename login }
  baseRefName headRefName headRefOid isCrossRepository
  additions deletions createdAt updatedAt mergedAt
  mergedBy { __typename login }
  mergeCommit { oid }
  labels(first: 0) { pageInfo { hasNextPage } nodes { name } }
  reviews(first: 0) { pageInfo { hasNextPage } nodes { state } }
  reviewThreads(first: 0) { pageInfo { hasNextPage } nodes { isResolved } }
  commits(last: 1) { nodes { commit { oid statusCheckRollup { contexts(first: 100) {
    pageInfo { hasNextPage }
    nodes {
      __typename
      ... on CheckRun { name status conclusion startedAt detailsUrl checkSuite { workflowRun { workflow { name } } } }
      ... on StatusContext { context state targetUrl createdAt }
    }
  } } } } }
}";

fn clip(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > 200 {
        s.chars().take(200).collect::<String>() + "…"
    } else {
        s
    }
}

fn message_of(response: &HttpResponse) -> String {
    let parsed: Option<Value> = serde_json::from_slice(&response.body).ok();
    let message = parsed
        .as_ref()
        .and_then(|v| v.get("message"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| String::from_utf8_lossy(&response.body).to_string());
    // GitHub's top-level message is often only "Validation Failed". The
    // useful part (the refused resource, field and code) is in `errors` and
    // must survive into the action log.
    let errors = parsed
        .as_ref()
        .and_then(|v| v.get("errors"))
        .filter(|v| !v.is_null())
        .map(|v| format!("; errors: {v}"))
        .unwrap_or_default();
    clip(&format!("HTTP {}: {message}{errors}", response.status))
}

fn classify_read(what: &str, response: HttpResponse) -> Read<(Value, HttpResponse)> {
    match response.status {
        200..=299 => {
            let value = serde_json::from_slice(&response.body)
                .map_err(|e| ReadError::unreadable(what, format!("the answer is not JSON: {e}")))?;
            Ok((value, response))
        }
        404 => Err(ReadError::NotFound {
            what: what.to_string(),
        }),
        status => Err(ReadError::Unreadable {
            what: what.to_string(),
            status: Some(status),
            detail: message_of(&response),
        }),
    }
}

fn expect_json(response: &HttpResponse, status: u16) -> Result<Value, String> {
    if response.status != status {
        return Err(message_of(response));
    }
    serde_json::from_slice(&response.body).map_err(|e| format!("not JSON: {e}"))
}

/// The `rel="next"` URL of a `Link` header.
fn next_link(link: &str) -> Option<String> {
    link.split(',').find_map(|part| {
        let (url, rel) = part.split_once(';')?;
        rel.contains("rel=\"next\"").then(|| {
            url.trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_string()
        })
    })
}

/// Percent-encode one path segment (or a path when `keep_slash`).
pub(crate) fn encode(s: &str, keep_slash: bool) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        let c = b as char;
        if c.is_ascii_alphanumeric()
            || matches!(c, '-' | '_' | '.' | '~')
            || (keep_slash && c == '/')
        {
            out.push(c);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn str_of(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn opt_str(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn time_of(v: &Value, key: &str) -> Option<Timestamp> {
    v.get(key)
        .and_then(Value::as_str)
        .and_then(Timestamp::parse)
}

/// The `status` of a compare answer.
fn compare_status_of(what: &str, v: &Value) -> Read<CompareStatus> {
    match v["status"].as_str() {
        Some("ahead") => Ok(CompareStatus::Ahead),
        Some("behind") => Ok(CompareStatus::Behind),
        Some("identical") => Ok(CompareStatus::Identical),
        Some("diverged") => Ok(CompareStatus::Diverged),
        other => Err(ReadError::unreadable(
            what,
            format!("unknown comparison status {other:?}"),
        )),
    }
}

fn object_type(s: &str) -> ObjectType {
    match s {
        "commit" => ObjectType::Commit,
        "tag" => ObjectType::Tag,
        _ => ObjectType::Other,
    }
}

/// GraphQL names an App by its slug; REST and the UI by `<slug>[bot]`. The
/// bridge compares logins in the REST spelling.
fn actor_gql(v: &Value) -> Option<Actor> {
    let login = v.get("login")?.as_str()?.to_string();
    let is_bot = v.get("__typename").and_then(Value::as_str) == Some("Bot");
    let login = if is_bot && !login.ends_with("[bot]") {
        format!("{login}[bot]")
    } else {
        login
    };
    Some(Actor { login, is_bot })
}

fn actor_rest(v: &Value) -> Option<Actor> {
    let login = v.get("login")?.as_str()?.to_string();
    let is_bot = v.get("type").and_then(Value::as_str) == Some("Bot");
    Some(Actor { login, is_bot })
}

/// The nodes of a GraphQL connection and whether GitHub cut it. A
/// connection without `nodes` or without a definite `hasNextPage` is
/// malformed, never empty.
fn connection<'a>(v: &'a Value, field: &str) -> Result<(&'a Vec<Value>, bool), String> {
    let conn = &v[field];
    let nodes = conn["nodes"]
        .as_array()
        .ok_or_else(|| format!("`{field}` carries no node list"))?;
    let more = conn["pageInfo"]["hasNextPage"]
        .as_bool()
        .ok_or_else(|| format!("`{field}` does not say whether it was cut"))?;
    Ok((nodes, more))
}

fn required_u64(v: &Value, key: &str, number: u64) -> Result<u64, String> {
    v[key]
        .as_u64()
        .ok_or_else(|| format!("PR #{number} carries no `{key}`"))
}

/// A PR node of the GraphQL query.
fn pull_from_gql(v: &Value) -> Result<PullRequest, String> {
    let number = v["number"].as_u64().ok_or("a PR without a number")?;
    let mut truncated = Vec::new();
    let (label_nodes, cut) = connection(v, "labels")?;
    if cut {
        truncated.push("labels".to_string());
    }
    let labels = label_nodes.iter().map(|l| str_of(l, "name")).collect();
    let (review_nodes, cut) = connection(v, "reviews")?;
    if cut {
        truncated.push("reviews".to_string());
    }
    let reviews = review_nodes
        .iter()
        .map(|r| Review {
            id: r["databaseId"].as_u64(),
            author: actor_gql(&r["author"]).map(|a| a.login),
            body: str_of(r, "body"),
            state: str_of(r, "state"),
            commit_sha: r["commit"]["oid"].as_str().map(str::to_string),
            submitted_at: time_of(r, "submittedAt"),
        })
        .collect();
    let (thread_nodes, cut) = connection(v, "reviewThreads")?;
    if cut {
        truncated.push("reviewThreads".to_string());
    }
    let threads = thread_nodes
        .iter()
        .map(|t| ReviewThread {
            resolved: t["isResolved"].as_bool().unwrap_or(false),
            outdated: t["isOutdated"].as_bool().unwrap_or(false),
            path: opt_str(t, "path"),
        })
        .collect();
    let head_sha = opt_str(v, "headRefOid").unwrap_or_default();
    let last_commit = &v["commits"]["nodes"][0]["commit"];
    let rollup = &last_commit["statusCheckRollup"];
    let mut checks = Vec::new();
    if last_commit["oid"].as_str() != Some(head_sha.as_str()) {
        // The rollup belongs to another commit than the head (a push GitHub
        // has not caught up with): it says nothing about the head.
        truncated.push("checks".to_string());
    } else if !rollup.is_null() {
        let (nodes, cut) = connection(rollup, "contexts")?;
        if cut {
            truncated.push("checks".to_string());
        }
        for c in nodes {
            checks.push(if c["__typename"].as_str() == Some("StatusContext") {
                CheckEntry {
                    kind: CheckKind::Status,
                    name: str_of(c, "context"),
                    workflow: None,
                    status: None,
                    conclusion: opt_str(c, "state"),
                    started_at: time_of(c, "createdAt"),
                    details_url: opt_str(c, "targetUrl"),
                }
            } else {
                CheckEntry {
                    kind: CheckKind::Run,
                    name: str_of(c, "name"),
                    workflow: c["checkSuite"]["workflowRun"]["workflow"]["name"]
                        .as_str()
                        .map(str::to_string),
                    status: opt_str(c, "status"),
                    conclusion: opt_str(c, "conclusion"),
                    started_at: c["startedAt"].as_str().and_then(Timestamp::parse_started),
                    details_url: opt_str(c, "detailsUrl"),
                }
            });
        }
    }
    let state = match v["state"].as_str() {
        Some("OPEN") => PrState::Open,
        Some("MERGED") => PrState::Merged,
        Some("CLOSED") => PrState::Closed,
        other => return Err(format!("PR #{number} has an unknown state {other:?}")),
    };
    let merged_at = time_of(v, "mergedAt");
    if state == PrState::Merged && merged_at.is_none() {
        return Err(format!("PR #{number} is merged but carries no merge time"));
    }
    let mergeable = match v["mergeable"].as_str() {
        Some("MERGEABLE") => Mergeable::Mergeable,
        Some("CONFLICTING") => Mergeable::Conflicting,
        _ => Mergeable::Unknown,
    };
    Ok(PullRequest {
        number,
        url: str_of(v, "url"),
        title: str_of(v, "title"),
        body: str_of(v, "body"),
        state,
        draft: v["isDraft"].as_bool().unwrap_or(false),
        author: actor_gql(&v["author"]),
        base_ref: str_of(v, "baseRefName"),
        head_ref: str_of(v, "headRefName"),
        cross_repository: v["isCrossRepository"].as_bool().unwrap_or(true),
        head_sha,
        labels,
        mergeable,
        merge_state: str_of(v, "mergeStateStatus"),
        additions: required_u64(v, "additions", number)?,
        deletions: required_u64(v, "deletions", number)?,
        created_at: time_of(v, "createdAt"),
        updated_at: time_of(v, "updatedAt"),
        merged_at,
        merged_by: actor_gql(&v["mergedBy"]),
        merge_commit_sha: v["mergeCommit"]["oid"].as_str().map(str::to_string),
        checks,
        reviews,
        threads,
        truncated,
    })
}

/// Every element mapped, or the read refused at the first malformed one.
fn all<T>(what: &str, items: &[Value], f: impl Fn(&Value) -> Option<T>) -> Read<Vec<T>> {
    items
        .iter()
        .map(|v| f(v).ok_or_else(|| ReadError::unreadable(what, "a malformed entry in the list")))
        .collect()
}

/// A ruleset's own page; `None` when a field the judgement needs is absent
/// or of the wrong type (a rule without a type, a pattern that is no text).
fn ruleset_of(v: &Value) -> Option<Ruleset> {
    let patterns = |key: &str| -> Option<Vec<String>> {
        v.get("conditions")?
            .get("ref_name")?
            .get(key)?
            .as_array()?
            .iter()
            .map(|p| p.as_str().map(str::to_string))
            .collect()
    };
    let mut rules = BTreeSet::new();
    let mut required_checks = BTreeSet::new();
    let listed = v.get("rules")?.as_array()?;
    for rule in listed {
        let kind = rule["type"].as_str()?;
        if kind == "required_status_checks" {
            for c in rule
                .get("parameters")?
                .get("required_status_checks")?
                .as_array()?
            {
                required_checks.insert(c["context"].as_str()?.to_string());
            }
        }
        rules.insert(kind.to_string());
    }
    Some(Ruleset {
        id: v["id"].as_u64()?,
        name: v["name"].as_str()?.to_string(),
        target: v["target"].as_str()?.to_string(),
        enforcement: v["enforcement"].as_str()?.to_string(),
        include: patterns("include")?,
        exclude: patterns("exclude")?,
        rules,
        required_checks,
        current_user_can_bypass: v["current_user_can_bypass"].as_str().map(str::to_string),
        // Read as far as the token may: an entry GitHub does not describe
        // whole is left out, which can only make a bypass look absent.
        bypass_actors: v["bypass_actors"]
            .as_array()
            .map(|actors| {
                actors
                    .iter()
                    .filter_map(|a| {
                        Some(BypassActor {
                            actor_type: a["actor_type"].as_str()?.to_string(),
                            actor_id: a["actor_id"].as_u64(),
                            bypass_mode: a["bypass_mode"].as_str()?.to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
    })
}

fn matching_refs(repo: &RepoSlug, kind: &str, prefix: &str) -> String {
    if prefix.is_empty() {
        format!("/repos/{repo}/git/matching-refs/{kind}?per_page=100")
    } else {
        format!(
            "/repos/{repo}/git/matching-refs/{kind}/{}?per_page=100",
            encode(prefix, true)
        )
    }
}

/// The body of a check run's creation (`create`) or update: a completed
/// run with its output.
fn check_run_body(run: &NewCheckRun, create: bool) -> Value {
    let mut body = json!({
        "name": run.name,
        "status": "completed",
        "conclusion": run.conclusion,
        "external_id": run.external_id,
        "output": {"title": run.title, "summary": run.summary},
    });
    if create {
        body["head_sha"] = json!(run.head_sha);
    }
    if let Some(url) = &run.details_url {
        body["details_url"] = json!(url);
    }
    body
}

fn git_ref(v: &Value, prefix: &str) -> Option<GitRef> {
    let full = v.get("ref")?.as_str()?;
    Some(GitRef {
        name: full.strip_prefix(prefix)?.to_string(),
        sha: v["object"]["sha"].as_str()?.to_string(),
        object_type: object_type(v["object"]["type"].as_str().unwrap_or("")),
    })
}

impl RestGitHub {
    /// Convert an open PR to a draft (`draft`) or mark it ready for review,
    /// and check that GitHub confirms the new state.
    fn set_draft(&self, repo: &RepoSlug, number: u64, draft: bool) -> Write<()> {
        let what = if draft {
            format!("draft of PR #{number}")
        } else {
            format!("ready for review of PR #{number}")
        };
        let data = self.graphql(repo, &what,
            "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){id}}}",
            json!({"owner": repo.owner, "name": repo.name, "number": number}))
            .map_err(|e| WriteError { what: what.clone(), status: None, detail: e.to_string() })?;
        let id = data["repository"]["pullRequest"]["id"]
            .as_str()
            .ok_or_else(|| WriteError {
                what: what.clone(),
                status: None,
                detail: "no PR node id".into(),
            })?;
        let mutation = if draft {
            "convertPullRequestToDraft"
        } else {
            "markPullRequestReadyForReview"
        };
        let result = self.write(repo, &what, "POST", "/graphql", Some(json!({
            "query": format!("mutation($id:ID!){{{mutation}(input:{{pullRequestId:$id}}){{pullRequest{{isDraft}}}}}}"),
            "variables": {"id": id}
        })), &[200])?;
        if result["data"][mutation]["pullRequest"]["isDraft"] == draft {
            Ok(())
        } else {
            Err(WriteError {
                what,
                status: None,
                detail: if draft {
                    "GitHub did not confirm draft conversion".into()
                } else {
                    "GitHub did not confirm the PR is ready for review".into()
                },
            })
        }
    }
}

impl GitHub for RestGitHub {
    fn identity(&self) -> Read<Identity> {
        match &self.credentials {
            Credentials::App { app_id, .. } => {
                let jwt = self
                    .jwt()
                    .map_err(|e| ReadError::unreadable("the GitHub App", e))?;
                let response = self
                    .raw("GET", "/app", &jwt, None, None)
                    .map_err(|e| ReadError::unreadable("the GitHub App", e))?;
                let (v, _) = classify_read("the GitHub App", response)?;
                Ok(Identity::App {
                    slug: str_of(&v, "slug"),
                    app_id: v["id"]
                        .as_u64()
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| app_id.clone()),
                })
            }
            Credentials::Token(token) => {
                let response = self
                    .raw("GET", "/user", token, None, None)
                    .map_err(|e| ReadError::unreadable("the token's user", e))?;
                let (v, _) = classify_read("the token's user", response)?;
                Ok(Identity::User {
                    login: str_of(&v, "login"),
                })
            }
        }
    }

    fn quota(&self, repo: &RepoSlug) -> Read<Vec<Quota>> {
        let what = format!("the GitHub quota of {repo}'s reader");
        let (v, _) = self.get_json(repo, &what, "/rate_limit")?;
        ["core", "graphql"]
            .iter()
            .map(|resource| {
                let q = &v["resources"][resource];
                let quota = (|| {
                    Some(Quota {
                        resource: resource.to_string(),
                        limit: q["limit"].as_u64()?,
                        remaining: q["remaining"].as_u64()?,
                        reset: Timestamp(
                            OffsetDateTime::from_unix_timestamp(q["reset"].as_i64()?).ok()?,
                        ),
                    })
                })();
                quota.ok_or_else(|| ReadError::unreadable(&what, format!("no `{resource}` quota")))
            })
            .collect()
    }

    fn default_branch(&self, repo: &RepoSlug) -> Read<String> {
        let what = format!("repository {repo}");
        let (v, _) = self.get_json(repo, &what, &format!("/repos/{repo}"))?;
        opt_str(&v, "default_branch")
            .ok_or_else(|| ReadError::unreadable(what, "no default branch in the answer"))
    }

    fn variable(&self, repo: &RepoSlug, name: &str) -> Read<Variable> {
        let what = format!("variable {name} of {repo}");
        let (v, _) = self.get_json(
            repo,
            &what,
            &format!("/repos/{repo}/actions/variables/{}", encode(name, false)),
        )?;
        let value = v["value"]
            .as_str()
            .ok_or_else(|| ReadError::unreadable(&what, "no value in the answer"))?;
        Ok(Variable {
            name: str_of(&v, "name"),
            value: value.to_string(),
            updated_at: opt_str(&v, "updated_at"),
        })
    }

    fn branches(&self, repo: &RepoSlug, prefix: &str) -> Read<Vec<GitRef>> {
        let what = format!("branches {prefix}* of {repo}");
        let items = self.get_pages(
            repo,
            &what,
            &matching_refs(repo, "heads", prefix),
            None,
            10_000,
        )?;
        all(&what, &items, |v| git_ref(v, "refs/heads/"))
    }

    fn tags(&self, repo: &RepoSlug, prefix: &str) -> Read<Vec<GitRef>> {
        let what = format!("tags {prefix}* of {repo}");
        let items = self.get_pages(
            repo,
            &what,
            &matching_refs(repo, "tags", prefix),
            None,
            100_000,
        )?;
        all(&what, &items, |v| git_ref(v, "refs/tags/"))
    }

    fn tag_object(&self, repo: &RepoSlug, sha: &str) -> Read<AnnotatedTag> {
        let what = format!("tag object {sha} of {repo}");
        let (v, _) = self.get_json(
            repo,
            &what,
            &format!("/repos/{repo}/git/tags/{}", encode(sha, false)),
        )?;
        Ok(AnnotatedTag {
            name: str_of(&v, "tag"),
            message: str_of(&v, "message"),
            tagger_date: time_of(&v["tagger"], "date"),
            target_sha: v["object"]["sha"]
                .as_str()
                .ok_or_else(|| ReadError::unreadable(&what, "no target object"))?
                .to_string(),
            target_type: object_type(v["object"]["type"].as_str().unwrap_or("")),
        })
    }

    fn commit(&self, repo: &RepoSlug, rev: &str) -> Read<Commit> {
        let what = format!("commit {rev} of {repo}");
        let (v, _) = self.get_json(
            repo,
            &what,
            &format!("/repos/{repo}/commits/{}", encode(rev, true)),
        )?;
        let sha = opt_str(&v, "sha").ok_or_else(|| ReadError::unreadable(&what, "no sha"))?;
        Ok(Commit {
            sha,
            message: str_of(&v["commit"], "message"),
            committer_date: time_of(&v["commit"]["committer"], "date"),
            parents: v["parents"]
                .as_array()
                .ok_or_else(|| ReadError::unreadable(&what, "no parent list in the answer"))?
                .iter()
                .map(|p| str_of(p, "sha"))
                .collect(),
        })
    }

    fn compare(&self, repo: &RepoSlug, base: &str, head: &str) -> Read<Comparison> {
        let what = format!("{base}...{head} in {repo}");
        let path = format!(
            "/repos/{repo}/compare/{}...{}?per_page=100",
            encode(base, true),
            encode(head, true)
        );
        let (first, _) = self.get_json(repo, &what, &path)?;
        let status = compare_status_of(&what, &first)?;
        let total = first["total_commits"]
            .as_u64()
            .ok_or_else(|| ReadError::unreadable(&what, "no commit count in the answer"))?;
        let summary = |c: &Value| CommitSummary {
            sha: str_of(c, "sha"),
            subject: str_of(&c["commit"], "message")
                .lines()
                .next()
                .unwrap_or("")
                .to_string(),
            committed_at: time_of(&c["commit"]["committer"], "date"),
            picked_from: picked_from(&str_of(&c["commit"], "message")),
        };
        let mut commits: Vec<CommitSummary> = first["commits"]
            .as_array()
            .map(|a| a.iter().map(summary).collect())
            .unwrap_or_default();
        let mut page = 2;
        while (commits.len() as u64) < total {
            let (v, _) = self.get_json(repo, &what, &format!("{path}&page={page}"))?;
            let more: Vec<CommitSummary> = v["commits"]
                .as_array()
                .map(|a| a.iter().map(summary).collect())
                .unwrap_or_default();
            if more.is_empty() {
                return Err(ReadError::unreadable(
                    &what,
                    format!("GitHub listed {} of {total} commits", commits.len()),
                ));
            }
            commits.extend(more);
            page += 1;
        }
        let files: Vec<String> = first["files"]
            .as_array()
            .ok_or_else(|| ReadError::unreadable(&what, "no file list in the answer"))?
            .iter()
            .map(|f| str_of(f, "filename"))
            .collect();
        // GitHub lists at most 300 files: a list that long may be cut. The
        // commits are still complete, so the comparison is read, its file
        // list marked cut (rule G7CK).
        let files_cut = files.len() >= COMPARE_FILES_CAP;
        Ok(Comparison {
            status,
            ahead_by: first["ahead_by"].as_u64().unwrap_or(0),
            behind_by: first["behind_by"].as_u64().unwrap_or(0),
            commits,
            files,
            files_cut,
            base_committed_at: time_of(&first["base_commit"]["commit"]["committer"], "date"),
        })
    }

    fn compare_status(&self, repo: &RepoSlug, base: &str, head: &str) -> Read<CompareStatus> {
        let what = format!("{base}...{head} in {repo}");
        // The status is given whatever the number of files or commits: one
        // request, and neither list is read.
        let path = format!(
            "/repos/{repo}/compare/{}...{}?per_page=1",
            encode(base, true),
            encode(head, true)
        );
        let (v, _) = self.get_json(repo, &what, &path)?;
        compare_status_of(&what, &v)
    }

    fn since_root(&self, repo: &RepoSlug, head: &str) -> Read<Comparison> {
        let what = format!("the history of {head} in {repo}");
        // Newest first, every page: a list cut is unreadable (get_pages).
        let listed = self.get_pages(
            repo,
            &what,
            &format!(
                "/repos/{repo}/commits?sha={}&per_page=100",
                encode(head, false)
            ),
            None,
            100_000,
        )?;
        let mut commits = listed
            .iter()
            .map(|c| {
                let sha = opt_str(c, "sha")
                    .ok_or_else(|| ReadError::unreadable(&what, "a commit without its sha"))?;
                Ok(CommitSummary {
                    sha,
                    subject: str_of(&c["commit"], "message")
                        .lines()
                        .next()
                        .unwrap_or("")
                        .to_string(),
                    committed_at: time_of(&c["commit"]["committer"], "date"),
                    picked_from: picked_from(&str_of(&c["commit"], "message")),
                })
            })
            .collect::<Read<Vec<CommitSummary>>>()?;
        commits.reverse();
        // Every path at `head`: the tree, whole or refused.
        let (tree, _) = self.get_json(
            repo,
            &what,
            &format!(
                "/repos/{repo}/git/trees/{}?recursive=1",
                encode(head, false)
            ),
        )?;
        if tree["truncated"].as_bool() != Some(false) {
            return Err(ReadError::unreadable(
                &what,
                "GitHub cut the tree, or did not say whether it did",
            ));
        }
        let files: Vec<String> = tree["tree"]
            .as_array()
            .ok_or_else(|| ReadError::unreadable(&what, "no tree in the answer"))?
            .iter()
            .filter(|e| e["type"].as_str() != Some("tree"))
            .map(|e| str_of(e, "path"))
            .collect();
        Ok(Comparison {
            status: CompareStatus::Ahead,
            ahead_by: commits.len() as u64,
            behind_by: 0,
            commits,
            files,
            // The tree is whole or refused.
            files_cut: false,
            base_committed_at: None,
        })
    }

    fn file(&self, repo: &RepoSlug, path: &str, rev: &str) -> Read<String> {
        self.file_from(repo, repo, path, rev)
    }

    fn file_from(&self, repo: &RepoSlug, source: &RepoSlug, path: &str, rev: &str) -> Read<String> {
        let what = format!("{path} at {rev} in {source}");
        // The token is `repo`'s; the file is `source`'s.
        let response = self
            .call(
                repo,
                "GET",
                &format!(
                    "/repos/{source}/contents/{}?ref={}",
                    encode(path, true),
                    encode(rev, false)
                ),
                None,
                Some("application/vnd.github.raw+json"),
            )
            .map_err(|(status, detail)| ReadError::Unreadable {
                what: what.clone(),
                status,
                detail,
            })?;
        match response.status {
            200 => String::from_utf8(response.body)
                .map_err(|_| ReadError::unreadable(&what, "the file is not UTF-8 text")),
            404 => Err(ReadError::NotFound { what }),
            status => Err(ReadError::Unreadable {
                what,
                status: Some(status),
                detail: message_of(&response),
            }),
        }
    }

    fn dir(&self, repo: &RepoSlug, path: &str, rev: &str) -> Read<Vec<String>> {
        let what = format!("{path}/ at {rev} in {repo}");
        let response = self
            .call(
                repo,
                "GET",
                &format!(
                    "/repos/{repo}/contents/{}?ref={}",
                    encode(path.trim_end_matches('/'), true),
                    encode(rev, false)
                ),
                None,
                None,
            )
            .map_err(|(status, detail)| ReadError::Unreadable {
                what: what.clone(),
                status,
                detail,
            })?;
        match response.status {
            200 => {
                let v: Value = serde_json::from_slice(&response.body)
                    .map_err(|_| ReadError::unreadable(&what, "the answer is not JSON"))?;
                let entries = v
                    .as_array()
                    .ok_or_else(|| ReadError::unreadable(&what, "not a directory"))?;
                let mut names: Vec<String> = entries
                    .iter()
                    .filter(|e| e["type"].as_str() == Some("file"))
                    .map(|e| str_of(e, "name"))
                    .filter(|n| !n.is_empty())
                    .collect();
                names.sort();
                Ok(names)
            }
            404 => Err(ReadError::NotFound { what }),
            status => Err(ReadError::Unreadable {
                what,
                status: Some(status),
                detail: message_of(&response),
            }),
        }
    }

    fn open_pulls(&self, repo: &RepoSlug, base: Option<&str>) -> Read<Vec<PullRequest>> {
        let what = format!("open PRs of {repo}");
        let mut out: Vec<PullRequest> = Vec::new();
        let total = self.pull_pages(repo, &what, "OPEN", base, 50, &mut |pull| {
            if !out.iter().any(|p| p.number == pull.number) {
                out.push(pull);
            }
            if out.len() > MAX_OPEN_PULLS {
                return Err(format!("more than {MAX_OPEN_PULLS} open PRs"));
            }
            Ok(true)
        })?;
        // Pages are offsets of a moving list: a PR updated between two pages
        // shifts the others, and one can be skipped. The count says so.
        if total != Some(out.len() as u64) {
            return Err(ReadError::unreadable(
                &what,
                format!(
                    "the list moved while it was read ({} read, GitHub counts {})",
                    out.len(),
                    total
                        .map(|t| t.to_string())
                        .unwrap_or_else(|| "nothing".into())
                ),
            ));
        }
        Ok(out)
    }

    fn pull(&self, repo: &RepoSlug, number: u64) -> Read<PullRequest> {
        let what = format!("PR #{number} of {repo}");
        let query = format!(
            "query($owner: String!, $name: String!, $number: Int!) {{
  repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ ...Pull }} }}
}}
{PULL_FRAGMENT}"
        );
        let data = self.graphql(
            repo,
            &what,
            &query,
            json!({"owner": repo.owner, "name": repo.name, "number": number}),
        )?;
        let node = &data["repository"]["pullRequest"];
        if node.is_null() {
            return Err(ReadError::NotFound { what });
        }
        pull_from_gql(node).map_err(|e| ReadError::unreadable(what, e))
    }

    fn updated_pull_rows(
        &self,
        repo: &RepoSlug,
        since: Option<Timestamp>,
        handled_at_since: &[u64],
        limit: usize,
    ) -> Read<Vec<PullRow>> {
        // The pull list, not the issue list: `/issues` needs the App's
        // Issues permission, which the App does not have (Pull requests read
        // is enough here). The pull list has no `since`, so with a checkpoint
        // it is walked newest update first down to the checkpoint, and the
        // oldest `limit` rows after it are kept. Pages are offsets of a
        // moving list, but a PR updated during the walk only moves up to
        // the first page: rows below shift down and repeat (deduplicated),
        // none is skipped but that PR, whose new update is after every row
        // read and so after the checkpoint this pass leaves.
        let what = format!("PRs updated since the sync checkpoint of {repo}");
        let direction = if since.is_some() { "desc" } else { "asc" };
        let mut rows: Vec<PullRow> = Vec::new();
        let mut seen = BTreeSet::new();
        for page in 1..=MAX_PAGES {
            let (value, _) = self.get_json(
                repo,
                &what,
                &format!("/repos/{repo}/pulls?state=all&sort=updated&direction={direction}&per_page=100&page={page}"),
            )?;
            let list = value
                .as_array()
                .ok_or_else(|| ReadError::unreadable(&what, "the PR list is not an array"))?;
            let mut past_checkpoint = false;
            for row in list {
                let Some(number) = row["number"].as_u64() else {
                    continue;
                };
                let updated = time_of(row, "updated_at");
                if let (Some(s), Some(u)) = (since, updated) {
                    if u < s {
                        past_checkpoint = true;
                        break;
                    }
                    if u == s && handled_at_since.contains(&number) {
                        continue;
                    }
                }
                if seen.insert(number) {
                    rows.push(PullRow {
                        number,
                        updated_at: updated,
                    });
                }
            }
            // Without a checkpoint the walk is oldest first: the first
            // `limit` rows are the ones to keep.
            let enough = since.is_none() && rows.len() >= limit;
            if past_checkpoint || enough || list.len() < 100 {
                break;
            }
            if page == MAX_PAGES {
                return Err(ReadError::unreadable(
                    &what,
                    format!("more than {MAX_PAGES} pages: the list would be cut"),
                ));
            }
        }
        rows.sort_by_key(|r| (r.updated_at, r.number));
        rows.truncate(limit);
        Ok(rows)
    }

    fn sync_pulls(&self, repo: &RepoSlug, numbers: &[u64]) -> Read<Vec<PullRequest>> {
        if numbers.is_empty() {
            return Ok(Vec::new());
        }
        let what = format!(
            "PRs {} of {repo}",
            numbers
                .iter()
                .map(|n| format!("#{n}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        // One alias per PR, by number: the same query serves the PRs after
        // the checkpoint and the PRs followed, with no node id to keep.
        let aliases: String = numbers
            .iter()
            .enumerate()
            .map(|(i, n)| format!("    p{i}: pullRequest(number: {n}) {{ ...SyncPull }}\n"))
            .collect();
        let query = format!(
            "query($owner: String!, $name: String!) {{\n  repository(owner: $owner, name: $name) {{\n{aliases}  }}\n}}\n{SYNC_FRAGMENT}"
        );
        let data = self.graphql_allowing_missing(
            repo,
            &what,
            &query,
            json!({"owner": repo.owner, "name": repo.name}),
        )?;
        let mut out = Vec::new();
        for i in 0..numbers.len() {
            let node = &data["repository"][format!("p{i}")];
            if node.is_null() {
                continue;
            }
            let mut pull = pull_from_gql(node).map_err(|e| ReadError::unreadable(&what, e))?;
            // Not asked: never read as "none".
            pull.truncated
                .extend(["labels", "reviews", "reviewThreads"].map(String::from));
            out.push(pull);
        }
        Ok(out)
    }

    fn merged_pulls(
        &self,
        repo: &RepoSlug,
        base: Option<&str>,
        since: Option<Timestamp>,
        limit: usize,
    ) -> Read<Vec<PullRequest>> {
        let what = format!(
            "PRs merged{} of {repo}",
            base.map(|b| format!(" into {b}")).unwrap_or_default()
        );
        let mut out: Vec<PullRequest> = Vec::new();
        self.pull_pages(repo, &what, "MERGED", base, 50, &mut |pull| {
            // Ordered by update time: once a PR was last updated before the
            // window, every later one was too (a merge updates a PR).
            if let (Some(since), Some(updated)) = (since, pull.updated_at) {
                if updated < since {
                    return Ok(false);
                }
            }
            let in_window = match (since, pull.merged_at) {
                (Some(since), Some(merged)) => merged >= since,
                _ => true,
            };
            if in_window && !out.iter().any(|p| p.number == pull.number) {
                out.push(pull);
            }
            if out.len() > limit {
                return Err(format!(
                    "more than {limit} merged PRs: the list would be cut"
                ));
            }
            Ok(true)
        })?;
        Ok(out)
    }

    fn closed_pulls(
        &self,
        repo: &RepoSlug,
        since: Timestamp,
        limit: usize,
    ) -> Read<Vec<PullRequest>> {
        let what = format!("PRs closed without merge of {repo}");
        let mut out: Vec<PullRequest> = Vec::new();
        // Small pages: the full fragment on 50 closed PRs takes GitHub close
        // to its timeout (a 502), and the window usually ends on the first page.
        self.pull_pages(repo, &what, "CLOSED", None, 10, &mut |pull| {
            // Newest update first: past the window, every later one is too.
            if pull.updated_at.is_some_and(|u| u < since) {
                return Ok(false);
            }
            if !out.iter().any(|p| p.number == pull.number) {
                out.push(pull);
            }
            if out.len() > limit {
                return Err(format!(
                    "more than {limit} closed PRs: the list would be cut"
                ));
            }
            Ok(true)
        })?;
        Ok(out)
    }

    fn pull_files(&self, repo: &RepoSlug, number: u64) -> Read<Vec<String>> {
        let what = format!("files of PR #{number} of {repo}");
        let items = self.get_pages(
            repo,
            &what,
            &format!("/repos/{repo}/pulls/{number}/files?per_page=100"),
            None,
            MAX_PULL_FILES - 1,
        )?;
        // A rename names both paths: moving a file out of a sensitive
        // directory touches that directory.
        let mut out = Vec::new();
        for f in &items {
            let name = opt_str(f, "filename")
                .ok_or_else(|| ReadError::unreadable(&what, "a file entry without a name"))?;
            if let Some(previous) = opt_str(f, "previous_filename") {
                out.push(previous);
            }
            out.push(name);
        }
        Ok(out)
    }

    fn commit_pulls(&self, repo: &RepoSlug, sha: &str) -> Read<Vec<CommitPull>> {
        let what = format!("PRs of commit {sha} in {repo}");
        let items = self.get_pages(
            repo,
            &what,
            &format!(
                "/repos/{repo}/commits/{}/pulls?per_page=100",
                encode(sha, false)
            ),
            None,
            1000,
        )?;
        all(&what, &items, |p| {
            Some(CommitPull {
                number: p["number"].as_u64()?,
                url: str_of(p, "html_url"),
                title: str_of(p, "title"),
                body: str_of(p, "body"),
                merged_at: time_of(p, "merged_at"),
                merge_commit_sha: opt_str(p, "merge_commit_sha"),
                base_ref: str_of(&p["base"], "ref"),
                head_ref: str_of(&p["head"], "ref"),
            })
        })
    }

    fn required_checks(&self, repo: &RepoSlug, branch: &str) -> Read<RequiredChecks> {
        let what = format!("required checks of {branch} in {repo}");
        let mut out = RequiredChecks::default();
        // Classic protection: 404 is an answer ("no protection rule").
        match self.get_json(
            repo,
            &what,
            &format!(
                "/repos/{repo}/branches/{}/protection/required_status_checks",
                encode(branch, false)
            ),
        ) {
            Ok((v, _)) => {
                out.strict |= v["strict"].as_bool().unwrap_or(false);
                for c in v["contexts"].as_array().into_iter().flatten() {
                    if let Some(c) = c.as_str() {
                        out.contexts.insert(c.to_string());
                    }
                }
                for c in v["checks"].as_array().into_iter().flatten() {
                    if let Some(c) = c["context"].as_str() {
                        out.contexts.insert(c.to_string());
                    }
                }
            }
            Err(ReadError::NotFound { .. }) => {}
            Err(e) => return Err(e),
        }
        // Rulesets: GitHub resolves which active rules apply to the branch.
        let rules = self.get_pages(
            repo,
            &what,
            &format!(
                "/repos/{repo}/rules/branches/{}?per_page=100",
                encode(branch, false)
            ),
            None,
            10_000,
        );
        let rules = match rules {
            Ok(r) => r,
            Err(ReadError::NotFound { .. }) => {
                return Err(ReadError::unreadable(
                    &what,
                    "the rules of the branch: not found",
                ));
            }
            Err(e) => return Err(e),
        };
        for rule in rules {
            if rule["type"].as_str() != Some("required_status_checks") {
                continue;
            }
            let params = &rule["parameters"];
            out.strict |= params["strict_required_status_checks_policy"]
                .as_bool()
                .unwrap_or(false);
            for c in params["required_status_checks"]
                .as_array()
                .into_iter()
                .flatten()
            {
                if let Some(c) = c["context"].as_str() {
                    out.contexts.insert(c.to_string());
                }
            }
        }
        Ok(out)
    }

    fn rulesets(&self, repo: &RepoSlug) -> Read<Vec<Ruleset>> {
        let what = format!("rulesets of {repo}");
        // The list names each ruleset; only its own page carries the
        // conditions and the rules. A 404 is no answer about rulesets.
        let not_found = |e: ReadError, of: &str| match e {
            ReadError::NotFound { .. } => ReadError::unreadable(&what, format!("{of}: not found")),
            e => e,
        };
        let listed = self
            .get_pages(
                repo,
                &what,
                &format!("/repos/{repo}/rulesets?includes_parents=true&per_page=100"),
                None,
                1000,
            )
            .map_err(|e| not_found(e, "the list"))?;
        let mut out = Vec::new();
        for entry in &listed {
            let id = entry["id"]
                .as_u64()
                .ok_or_else(|| ReadError::unreadable(&what, "a ruleset without an id"))?;
            let (v, _) = self
                .get_json(
                    repo,
                    &what,
                    &format!("/repos/{repo}/rulesets/{id}?includes_parents=true"),
                )
                .map_err(|e| not_found(e, &format!("ruleset {id}")))?;
            out.push(ruleset_of(&v).ok_or_else(|| {
                ReadError::unreadable(&what, format!("ruleset {id}: a malformed answer"))
            })?);
        }
        Ok(out)
    }

    fn issue_comments(&self, repo: &RepoSlug, number: u64) -> Read<Vec<Comment>> {
        let what = format!("comments of #{number} of {repo}");
        let items = self.get_pages(
            repo,
            &what,
            &format!("/repos/{repo}/issues/{number}/comments?per_page=100"),
            None,
            10_000,
        )?;
        all(&what, &items, |c| {
            Some(Comment {
                id: c["id"].as_u64()?,
                author: actor_rest(&c["user"]),
                body: str_of(c, "body"),
                created_at: time_of(c, "created_at"),
                url: str_of(c, "html_url"),
            })
        })
    }

    fn check_runs(&self, repo: &RepoSlug, sha: &str, name: &str) -> Read<Vec<CheckRunInfo>> {
        let what = format!("check runs {name} of {sha} in {repo}");
        let items = self.get_pages(
            repo,
            &what,
            &format!(
                "/repos/{repo}/commits/{}/check-runs?check_name={}&filter=latest&per_page=100",
                encode(sha, false),
                encode(name, false)
            ),
            Some("check_runs"),
            1_000,
        )?;
        all(&what, &items, |r| {
            Some(CheckRunInfo {
                id: r["id"].as_u64()?,
                name: str_of(r, "name"),
                app: r["app"]["slug"].as_str().map(str::to_string),
                conclusion: opt_str(r, "conclusion"),
                external_id: opt_str(r, "external_id"),
            })
        })
    }

    fn release(&self, repo: &RepoSlug, tag: &str) -> Read<Release> {
        let what = format!("release {tag} of {repo}");
        let (v, _) = self.get_json(
            repo,
            &what,
            &format!("/repos/{repo}/releases/tags/{}", encode(tag, false)),
        )?;
        Ok(Release {
            id: v["id"].as_u64().unwrap_or_default(),
            tag: str_of(&v, "tag_name"),
            url: str_of(&v, "html_url"),
            body: str_of(&v, "body"),
            draft: v["draft"].as_bool().unwrap_or(false),
            prerelease: v["prerelease"].as_bool().unwrap_or(false),
            published_at: time_of(&v, "published_at"),
            author: actor_rest(&v["author"]),
        })
    }

    fn workflow_runs(
        &self,
        repo: &RepoSlug,
        workflow: &str,
        branch: Option<&str>,
        head_sha: Option<&str>,
        event: Option<&str>,
    ) -> Read<Vec<WorkflowRun>> {
        let what = format!("runs of {workflow} in {repo}");
        let mut path = format!(
            "/repos/{repo}/actions/workflows/{}/runs?per_page=100",
            encode(workflow, false)
        );
        for (k, v) in [("branch", branch), ("head_sha", head_sha), ("event", event)] {
            if let Some(v) = v {
                path.push_str(&format!("&{k}={}", encode(v, false)));
            }
        }
        let (v, _) = self.get_json(repo, &what, &path)?;
        let runs = v["workflow_runs"]
            .as_array()
            .ok_or_else(|| ReadError::unreadable(&what, "no run list in the answer"))?;
        all(&what, runs, |r| {
            Some(WorkflowRun {
                id: r["id"].as_u64()?,
                head_sha: str_of(r, "head_sha"),
                head_branch: str_of(r, "head_branch"),
                event: str_of(r, "event"),
                display_title: str_of(r, "display_title"),
                status: str_of(r, "status"),
                conclusion: opt_str(r, "conclusion"),
                // Absent reads as the first attempt: a rerun is then
                // still awaited, never presumed spent.
                attempt: r["run_attempt"].as_u64().unwrap_or(1),
                url: str_of(r, "html_url"),
                created_at: time_of(r, "created_at"),
                updated_at: time_of(r, "updated_at"),
            })
        })
    }

    fn run_jobs(&self, repo: &RepoSlug, run_id: u64) -> Read<Vec<Job>> {
        let what = format!("jobs of run {run_id} of {repo}");
        let items = self.get_pages(
            repo,
            &what,
            &format!("/repos/{repo}/actions/runs/{run_id}/jobs?per_page=100"),
            Some("jobs"),
            10_000,
        )?;
        Ok(items
            .iter()
            .map(|j| Job {
                name: str_of(j, "name"),
                conclusion: opt_str(j, "conclusion"),
            })
            .collect())
    }

    fn run_artifacts(&self, repo: &RepoSlug, run_id: u64) -> Read<Vec<Artifact>> {
        let what = format!("artifacts of run {run_id} of {repo}");
        let items = self.get_pages(
            repo,
            &what,
            &format!("/repos/{repo}/actions/runs/{run_id}/artifacts?per_page=100"),
            Some("artifacts"),
            10_000,
        )?;
        all(&what, &items, |a| {
            Some(Artifact {
                id: a["id"].as_u64()?,
                name: str_of(a, "name"),
                expired: a["expired"].as_bool().unwrap_or(false),
            })
        })
    }

    fn artifact_file(&self, repo: &RepoSlug, artifact_id: u64, path: &str) -> Read<String> {
        let what = format!("{path} in artifact {artifact_id} of {repo}");
        let unreadable = |status: Option<u16>, detail: String| ReadError::Unreadable {
            what: what.clone(),
            status,
            detail,
        };
        let mut response = self
            .call(
                repo,
                "GET",
                &format!("/repos/{repo}/actions/artifacts/{artifact_id}/zip"),
                None,
                None,
            )
            .map_err(|(status, detail)| unreadable(status, detail))?;
        // GitHub answers with a short-lived link to the zip: followed
        // without the token, which goes to the API host and nowhere else.
        if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
            let location = response
                .header("location")
                .ok_or_else(|| {
                    unreadable(Some(response.status), "a redirect with no location".into())
                })?
                .to_string();
            response = self
                .transport
                .send(HttpRequest {
                    method: "GET",
                    url: location,
                    headers: vec![(
                        "User-Agent".to_string(),
                        concat!("spl-asdlc/", env!("CARGO_PKG_VERSION")).to_string(),
                    )],
                    body: None,
                })
                .map_err(|e| unreadable(None, e))?;
        }
        match response.status {
            200 => {}
            // The artifact itself is gone (deleted, or expired and purged).
            404 | 410 => {
                return Err(unreadable(
                    Some(response.status),
                    "the artifact could not be downloaded".into(),
                ));
            }
            status => return Err(unreadable(Some(status), message_of(&response))),
        }
        match super::zip::extract(&response.body, path, MAX_ARTIFACT_FILE) {
            Ok(bytes) => String::from_utf8(bytes)
                .map_err(|_| ReadError::unreadable(&what, "the file is not UTF-8 text")),
            Err(super::zip::ZipError::Absent) => Err(ReadError::NotFound { what }),
            Err(super::zip::ZipError::Unreadable(e)) => Err(ReadError::unreadable(&what, e)),
        }
    }

    fn merge_pull(
        &self,
        repo: &RepoSlug,
        number: u64,
        head_sha: &str,
        method: MergeMethod,
    ) -> Write<String> {
        let v = self.write(
            repo,
            &format!("merge of PR #{number}"),
            "PUT",
            &format!("/repos/{repo}/pulls/{number}/merge"),
            Some(json!({"sha": head_sha, "merge_method": method.as_str()})),
            &[200],
        )?;
        match (v["merged"].as_bool(), opt_str(&v, "sha")) {
            (Some(true), Some(sha)) => Ok(sha),
            _ => Err(WriteError {
                what: format!("merge of PR #{number}"),
                status: Some(200),
                detail: "GitHub did not confirm the merge".into(),
            }),
        }
    }

    fn draft_pull(&self, repo: &RepoSlug, number: u64) -> Write<()> {
        self.set_draft(repo, number, true)
    }

    fn ready_pull(&self, repo: &RepoSlug, number: u64) -> Write<()> {
        self.set_draft(repo, number, false)
    }

    fn conflict_files(&self, repo: &RepoSlug, pr: &PullRequest) -> Read<Vec<String>> {
        let token = self
            .token(repo)
            .map_err(|e| ReadError::unreadable("merge preview", e))?;
        super::merge_preview::conflicts(repo, pr, &token)
            .map_err(|e| ReadError::unreadable("merge preview", e))
    }

    fn update_branch(&self, repo: &RepoSlug, number: u64, head_sha: &str) -> Write<()> {
        self.write(
            repo,
            &format!("update of the branch of PR #{number}"),
            "PUT",
            &format!("/repos/{repo}/pulls/{number}/update-branch"),
            Some(json!({"expected_head_sha": head_sha})),
            &[202],
        )
        .map(|_| ())
    }

    fn reset_branch(&self, repo: &RepoSlug, branch: &str, sha: &str) -> Write<()> {
        self.write(
            repo,
            &format!("reset of branch {branch}"),
            "PATCH",
            &format!("/repos/{repo}/git/refs/heads/{}", encode(branch, true)),
            Some(json!({"sha": sha, "force": true})),
            &[200],
        )
        .map(|_| ())
    }

    fn delete_branch(&self, repo: &RepoSlug, branch: &str) -> Write<()> {
        self.write(
            repo,
            &format!("deletion of branch {branch}"),
            "DELETE",
            &format!("/repos/{repo}/git/refs/heads/{}", encode(branch, true)),
            None,
            &[204],
        )
        .map(|_| ())
    }

    fn create_branch(&self, repo: &RepoSlug, branch: &str, sha: &str) -> Write<()> {
        self.write(
            repo,
            &format!("creation of branch {branch}"),
            "POST",
            &format!("/repos/{repo}/git/refs"),
            Some(json!({"ref": format!("refs/heads/{branch}"), "sha": sha})),
            &[201],
        )
        .map(|_| ())
    }

    fn create_tag(&self, repo: &RepoSlug, tag: &str, sha: &str, message: &str) -> Write<()> {
        let object = self.write(
            repo,
            &format!("tag object {tag}"),
            "POST",
            &format!("/repos/{repo}/git/tags"),
            Some(json!({"tag": tag, "message": message, "object": sha, "type": "commit"})),
            &[201],
        )?;
        let object_sha = object["sha"].as_str().unwrap_or_default().to_string();
        if object_sha.is_empty() {
            return Err(WriteError {
                what: format!("tag object {tag}"),
                status: Some(201),
                detail: "GitHub returned no tag object sha".to_string(),
            });
        }
        self.write(
            repo,
            &format!("creation of tag {tag}"),
            "POST",
            &format!("/repos/{repo}/git/refs"),
            Some(json!({"ref": format!("refs/tags/{tag}"), "sha": object_sha})),
            &[201],
        )
        .map(|_| ())
    }

    fn create_release(&self, repo: &RepoSlug, tag: &str, name: &str, body: &str) -> Write<Release> {
        let v = self.write(
            repo,
            &format!("release {tag}"),
            "POST",
            &format!("/repos/{repo}/releases"),
            Some(json!({"tag_name": tag, "name": name, "body": body, "draft": false, "prerelease": false})),
            &[201],
        )?;
        Ok(Release {
            id: v["id"].as_u64().unwrap_or_default(),
            tag: str_of(&v, "tag_name"),
            url: str_of(&v, "html_url"),
            body: str_of(&v, "body"),
            draft: v["draft"].as_bool().unwrap_or(false),
            prerelease: v["prerelease"].as_bool().unwrap_or(false),
            published_at: time_of(&v, "published_at"),
            author: actor_rest(&v["author"]),
        })
    }

    fn delete_release(&self, repo: &RepoSlug, release_id: u64) -> Write<()> {
        self.write(
            repo,
            &format!("deletion of release {release_id}"),
            "DELETE",
            &format!("/repos/{repo}/releases/{release_id}"),
            None,
            &[204],
        )
        .map(|_| ())
    }

    fn delete_tag(&self, repo: &RepoSlug, tag: &str) -> Write<()> {
        self.write(
            repo,
            &format!("deletion of tag {tag}"),
            "DELETE",
            &format!("/repos/{repo}/git/refs/tags/{}", encode(tag, true)),
            None,
            &[204],
        )
        .map(|_| ())
    }

    fn add_labels(&self, repo: &RepoSlug, number: u64, labels: &[String]) -> Write<()> {
        self.write(
            repo,
            &format!("labels on #{number}"),
            "POST",
            &format!("/repos/{repo}/issues/{number}/labels"),
            Some(json!({"labels": labels})),
            &[200],
        )
        .map(|_| ())
    }

    fn remove_label(&self, repo: &RepoSlug, number: u64, label: &str) -> Write<()> {
        self.write(
            repo,
            &format!("removal of label {label} from #{number}"),
            "DELETE",
            &format!(
                "/repos/{repo}/issues/{number}/labels/{}",
                encode(label, false)
            ),
            None,
            &[200],
        )
        .map(|_| ())
    }

    fn comment(&self, repo: &RepoSlug, number: u64, body: &str) -> Write<Comment> {
        let v = self.write(
            repo,
            &format!("comment on #{number}"),
            "POST",
            &format!("/repos/{repo}/issues/{number}/comments"),
            Some(json!({"body": body})),
            &[201],
        )?;
        let id = v["id"].as_u64().ok_or_else(|| WriteError {
            what: format!("comment on #{number}"),
            status: Some(201),
            detail: "GitHub answered no comment id".into(),
        })?;
        Ok(Comment {
            id,
            author: actor_rest(&v["user"]),
            body: str_of(&v, "body"),
            created_at: time_of(&v, "created_at"),
            url: str_of(&v, "html_url"),
        })
    }

    fn create_check_run(&self, repo: &RepoSlug, run: &NewCheckRun) -> Write<u64> {
        let what = format!("check run {} on {}", run.name, run.head_sha);
        let v = self.write(
            repo,
            &what,
            "POST",
            &format!("/repos/{repo}/check-runs"),
            Some(check_run_body(run, true)),
            &[201],
        )?;
        v["id"].as_u64().ok_or_else(|| WriteError {
            what,
            status: Some(201),
            detail: "GitHub answered no check run id".into(),
        })
    }

    fn update_check_run(&self, repo: &RepoSlug, id: u64, run: &NewCheckRun) -> Write<()> {
        self.write(
            repo,
            &format!("update of check run {id} ({})", run.name),
            "PATCH",
            &format!("/repos/{repo}/check-runs/{id}"),
            Some(check_run_body(run, false)),
            &[200],
        )
        .map(|_| ())
    }

    fn update_comment(&self, repo: &RepoSlug, comment_id: u64, body: &str) -> Write<()> {
        self.write(
            repo,
            &format!("update of comment {comment_id}"),
            "PATCH",
            &format!("/repos/{repo}/issues/comments/{comment_id}"),
            Some(json!({"body": body})),
            &[200],
        )
        .map(|_| ())
    }

    fn put_file(
        &self,
        repo: &RepoSlug,
        branch: &str,
        path: &str,
        content: &str,
        message: &str,
    ) -> Write<String> {
        let what = format!("{path} on {branch}");
        // Replacing a file needs the blob it replaces.
        let existing = match self.call(
            repo,
            "GET",
            &format!(
                "/repos/{repo}/contents/{}?ref={}",
                encode(path, true),
                encode(branch, false)
            ),
            None,
            None,
        ) {
            Ok(r) if r.status == 200 => serde_json::from_slice::<Value>(&r.body)
                .ok()
                .and_then(|v| opt_str(&v, "sha")),
            Ok(r) if r.status == 404 => None,
            Ok(r) => {
                return Err(WriteError {
                    what,
                    status: Some(r.status),
                    detail: message_of(&r),
                });
            }
            Err((status, detail)) => {
                return Err(WriteError {
                    what,
                    status,
                    detail,
                });
            }
        };
        let mut body = json!({
            "message": message,
            "content": base64::engine::general_purpose::STANDARD.encode(content),
            "branch": branch,
        });
        if let Some(sha) = existing {
            body["sha"] = json!(sha);
        }
        let v = self.write(
            repo,
            &what,
            "PUT",
            &format!("/repos/{repo}/contents/{}", encode(path, true)),
            Some(body),
            &[200, 201],
        )?;
        Ok(str_of(&v["commit"], "sha"))
    }

    fn commit_files(
        &self,
        repo: &RepoSlug,
        branch: &str,
        parent: &str,
        files: &[(String, String)],
        message: &str,
    ) -> Write<String> {
        let base = self.write(
            repo,
            &format!("the commit {parent}"),
            "GET",
            &format!("/repos/{repo}/git/commits/{}", encode(parent, true)),
            None,
            &[200],
        )?;
        let base_tree = str_of(&base["tree"], "sha");
        let entries: Vec<Value> = files
            .iter()
            .map(|(path, content)| {
                json!({"path": path, "mode": "100644", "type": "blob", "content": content})
            })
            .collect();
        let tree = self.write(
            repo,
            &format!("the tree of a commit on {branch}"),
            "POST",
            &format!("/repos/{repo}/git/trees"),
            Some(json!({"base_tree": base_tree, "tree": entries})),
            &[201],
        )?;
        let commit = self.write(
            repo,
            &format!("a commit on {branch}"),
            "POST",
            &format!("/repos/{repo}/git/commits"),
            Some(json!({"message": message, "tree": str_of(&tree, "sha"), "parents": [parent]})),
            &[201],
        )?;
        let sha = str_of(&commit, "sha");
        if sha.is_empty() {
            return Err(WriteError {
                what: format!("a commit on {branch}"),
                status: Some(201),
                detail: "GitHub returned no commit sha".to_string(),
            });
        }
        self.write(
            repo,
            &format!("{branch} moved to {sha}"),
            "PATCH",
            &format!("/repos/{repo}/git/refs/heads/{}", encode(branch, true)),
            Some(json!({"sha": sha, "force": false})),
            &[200],
        )?;
        Ok(sha)
    }

    fn create_pull(
        &self,
        repo: &RepoSlug,
        head: &str,
        base: &str,
        title: &str,
        body: &str,
    ) -> Write<u64> {
        let v = self.write(
            repo,
            &format!("PR {head} -> {base}"),
            "POST",
            &format!("/repos/{repo}/pulls"),
            Some(json!({"head": head, "base": base, "title": title, "body": body})),
            &[201],
        )?;
        v["number"].as_u64().ok_or_else(|| WriteError {
            what: format!("PR {head} -> {base}"),
            status: Some(201),
            detail: "GitHub answered no PR number".into(),
        })
    }

    fn dispatch_workflow(
        &self,
        repo: &RepoSlug,
        workflow: &str,
        git_ref: &str,
        inputs: &[(String, String)],
    ) -> Write<()> {
        let inputs: serde_json::Map<String, Value> =
            inputs.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        self.write(
            repo,
            &format!("dispatch of {workflow} on {git_ref}"),
            "POST",
            &format!(
                "/repos/{repo}/actions/workflows/{}/dispatches",
                encode(workflow, false)
            ),
            Some(json!({"ref": git_ref, "inputs": inputs})),
            &[204],
        )
        .map(|_| ())
    }

    fn request_reviewers(&self, repo: &RepoSlug, number: u64, logins: &[String]) -> Write<()> {
        self.write(
            repo,
            &format!("review request on PR #{number}"),
            "POST",
            &format!("/repos/{repo}/pulls/{number}/requested_reviewers"),
            Some(json!({"reviewers": logins})),
            &[201],
        )
        .map(|_| ())
    }

    fn dismiss_review(
        &self,
        repo: &RepoSlug,
        number: u64,
        review_id: u64,
        message: &str,
    ) -> Write<()> {
        self.write(
            repo,
            &format!("dismissal of review {review_id} on PR #{number}"),
            "PUT",
            &format!("/repos/{repo}/pulls/{number}/reviews/{review_id}/dismissals"),
            Some(json!({"message": message, "event": "DISMISS"})),
            &[200],
        )
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests;
