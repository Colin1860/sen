//! Read-only access to one GitLab merge request: what it is called, who wrote it, and which
//! two commits it compares. Nothing here writes to GitLab.
//!
//! The token is read from `GITLAB_TOKEN`, else from the `glab` CLI. It is sent only in the
//! `PRIVATE-TOKEN` header, only over https, never with a redirect, and never logged or stored.
//! Without a token the API is asked anonymously, which works for public projects.

use std::process::{Command, Stdio};
use std::time::Duration;

use eyre::{Result, WrapErr as _, bail, ensure};
use serde::{Deserialize, Serialize};

/// A merge request URL, taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MrUrl {
    /// Host, with a port if the URL has one.
    pub host: String,
    /// `group/subgroup/project`.
    pub project: String,
    pub iid: u64,
}

impl MrUrl {
    /// Parses `https://host/group/project/-/merge_requests/142`, with or without anything after
    /// the number (`/diffs`, `?…`, `#…`).
    pub fn parse(url: &str) -> Result<MrUrl> {
        let Some(rest) = url.strip_prefix("https://") else {
            bail!("the merge request URL must start with https://, got {url}");
        };
        let rest = rest.split(['?', '#']).next().unwrap_or_default();
        let (host, path) = rest.split_once('/').ok_or_else(|| eyre::eyre!("no path in {url}"))?;
        let (project, tail) = path
            .split_once("/-/merge_requests/")
            .ok_or_else(|| eyre::eyre!("not a merge request URL (no /-/merge_requests/): {url}"))?;
        let iid = tail.split('/').next().unwrap_or_default();
        let iid: u64 = iid.parse().wrap_err_with(|| format!("no merge request number in {url}"))?;
        ensure!(
            !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')),
            "unexpected host in {url}"
        );
        ensure!(
            !project.is_empty()
                && project.split('/').all(|s| {
                    !s.is_empty()
                        && !s.starts_with('.')
                        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
                }),
            "unexpected project path in {url}"
        );
        Ok(MrUrl { host: host.to_ascii_lowercase(), project: project.to_owned(), iid })
    }

    /// The host without a port, as it appears in ssh remotes.
    pub fn hostname(&self) -> &str {
        self.host.split(':').next().unwrap_or(&self.host)
    }

    fn api(&self) -> String {
        format!(
            "https://{}/api/v4/projects/{}/merge_requests/{}",
            self.host,
            self.project.replace('/', "%2F"),
            self.iid
        )
    }
}

/// What sen needs to know about a merge request.
#[derive(Debug, Clone, Serialize)]
pub struct MergeRequest {
    pub iid: u64,
    pub title: String,
    pub author: String,
    pub web_url: String,
    pub source_branch: String,
    pub target_branch: String,
    /// The merge base GitLab diffs against.
    pub base_sha: String,
    pub head_sha: String,
}

#[derive(Deserialize)]
struct ApiMr {
    iid: u64,
    title: String,
    author: ApiUser,
    web_url: String,
    source_branch: String,
    target_branch: String,
    diff_refs: Option<ApiDiffRefs>,
}

#[derive(Deserialize)]
struct ApiUser {
    name: String,
}

#[derive(Deserialize)]
struct ApiDiffRefs {
    base_sha: Option<String>,
    head_sha: Option<String>,
}

/// Reads one merge request from the GitLab API.
pub fn fetch(url: &MrUrl) -> Result<MergeRequest> {
    let token = token(url);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        // A redirect would carry the token header to wherever it points.
        .max_redirects(0)
        .user_agent(concat!("sen/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut req = agent.get(&url.api());
    if let Some(token) = &token {
        req = req.header("PRIVATE-TOKEN", token);
    }
    let mut res = req.call().wrap_err_with(|| format!("asking {} about !{}", url.host, url.iid))?;
    let hint = if token.is_some() {
        ""
    } else {
        " No token was used, so only public projects can be read: set GITLAB_TOKEN (read_api scope) for others."
    };
    match res.status().as_u16() {
        200 => {}
        401 if token.is_some() => {
            bail!("GitLab at {} did not accept the token (401). It needs the read_api scope.", url.host)
        }
        s @ (401 | 403) => bail!("{} on {} cannot be read ({s}).{hint}", url.project, url.host),
        404 => bail!(
            "GitLab at {} has no merge request !{} in {} that can be seen (404).{hint}",
            url.host,
            url.iid,
            url.project
        ),
        s => bail!("GitLab at {} answered {s} for !{}.", url.host, url.iid),
    }
    let mr: ApiMr = res.body_mut().read_json().wrap_err("reading GitLab's answer")?;
    let refs = mr.diff_refs.ok_or_else(|| eyre::eyre!("GitLab has no diff for !{} yet", mr.iid))?;
    let (Some(base_sha), Some(head_sha)) = (refs.base_sha, refs.head_sha) else {
        bail!("GitLab has no diff for !{} yet", mr.iid);
    };
    ensure!(is_sha(&base_sha) && is_sha(&head_sha), "GitLab sent commit ids that do not look like ids");
    Ok(MergeRequest {
        iid: mr.iid,
        title: mr.title,
        author: mr.author.name,
        web_url: mr.web_url,
        source_branch: mr.source_branch,
        target_branch: mr.target_branch,
        base_sha,
        head_sha,
    })
}

fn is_sha(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// `GITLAB_TOKEN`, else the token `glab` has stored for this host, else none.
fn token(url: &MrUrl) -> Option<String> {
    if let Ok(t) = std::env::var("GITLAB_TOKEN") {
        let t = t.trim().to_owned();
        if !t.is_empty() {
            return Some(t);
        }
    }
    let out = Command::new("glab")
        .args(["config", "get", "token", "--host", url.hostname()])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    if let Ok(out) = out
        && out.status.success()
    {
        let t = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if !t.is_empty() {
            return Some(t);
        }
    }
    None
}

/// Whether a git remote URL points at this project: https, ssh or scp-like, with or
/// without `.git`, any user and port.
pub fn remote_matches(remote: &str, url: &MrUrl) -> bool {
    let rest = remote
        .strip_prefix("https://")
        .or_else(|| remote.strip_prefix("http://"))
        .or_else(|| remote.strip_prefix("ssh://"))
        .or_else(|| remote.strip_prefix("git://"));
    let (host, path) = match rest {
        Some(rest) => match rest.split_once('/') {
            Some((h, p)) => (h, p),
            None => return false,
        },
        // scp-like: user@host:group/project.git
        None => match remote.split_once(':') {
            Some((h, p)) if !h.contains('/') => (h, p),
            _ => return false,
        },
    };
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    host.eq_ignore_ascii_case(url.hostname()) && path.eq_ignore_ascii_case(&url.project)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_merge_request_urls() {
        let u = MrUrl::parse("https://gitlab.example.com/team/sub/tiles/-/merge_requests/142/diffs?view=x#n").unwrap();
        assert_eq!(u, MrUrl { host: "gitlab.example.com".into(), project: "team/sub/tiles".into(), iid: 142 });
        assert_eq!(u.api(), "https://gitlab.example.com/api/v4/projects/team%2Fsub%2Ftiles/merge_requests/142");
        let p = MrUrl::parse("https://git.local:8443/a/b/-/merge_requests/7").unwrap();
        assert_eq!((p.host.as_str(), p.hostname()), ("git.local:8443", "git.local"));
    }

    #[test]
    fn refuses_odd_urls() {
        for bad in [
            "http://gitlab.com/a/b/-/merge_requests/1",
            "https://gitlab.com/a/b/merge_requests/1",
            "https://gitlab.com/a/b/-/merge_requests/x",
            "https://gitlab.com/../b/-/merge_requests/1",
            "https://gitlab.com/a/%2F/-/merge_requests/1",
            "https://user@evil.com/a/b/-/merge_requests/1",
            "https://gitlab.com//-/merge_requests/1",
        ] {
            assert!(MrUrl::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn matches_remotes_in_all_spellings() {
        let u = MrUrl::parse("https://gitlab.example.com/team/tiles/-/merge_requests/1").unwrap();
        for good in [
            "git@gitlab.example.com:team/tiles.git",
            "git@gitlab.example.com:team/tiles",
            "ssh://git@gitlab.example.com:2222/team/tiles.git",
            "https://gitlab.example.com/team/tiles.git",
            "https://oauth2@gitlab.example.com/Team/Tiles/",
        ] {
            assert!(remote_matches(good, &u), "{good}");
        }
        for bad in [
            "git@gitlab.example.com:team/tiles-fork.git",
            "git@github.com:team/tiles.git",
            "https://gitlab.example.com/other/team/tiles.git",
            "/local/path/tiles",
        ] {
            assert!(!remote_matches(bad, &u), "{bad}");
        }
    }
}
