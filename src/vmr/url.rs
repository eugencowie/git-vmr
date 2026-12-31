use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// A child repo's remote URL, absolute or relative to the root repo's.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(try_from = "String")]
pub struct RepoUrl(String);

impl RepoUrl
{
    pub fn parse(url: String) -> Result<RepoUrl, String>
    {
        // Require something to clone from
        if url.is_empty()
        {
            return Err("url must not be empty".to_owned());
        }

        // Git would take it for an option
        if url.starts_with('-')
        {
            return Err("url must not start with '-'".to_owned());
        }

        Ok(RepoUrl(url))
    }

    pub fn as_str(&self) -> &str
    {
        &self.0
    }

    /// The URL without a user name or password if it is an HTTP one, where
    /// they are often a personal access token. Other URLs keep theirs: the
    /// `git` in `git@host:path` is needed and no secret.
    pub fn without_credentials(self) -> RepoUrl
    {
        // Require an HTTP URL
        let Some((scheme, rest)) = self.0.split_once("://")
        else
        {
            return self;
        };
        if !["http", "https"].contains(&scheme.to_ascii_lowercase().as_str())
        {
            return self;
        }

        // Drop everything up to the last `@` before the path
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        match rest[..end].rfind('@')
        {
            Some(at) => RepoUrl(format!("{scheme}://{}", &rest[at + 1..])),
            None => self
        }
    }

    /// Whether the URL is a relative path, which git resolves against the repo
    /// it is configured in.
    pub fn is_relative_path(&self) -> bool
    {
        is_relative_path(&self.0)
    }

    /// Whether the URL is relative to the root repo's, as a URL starting
    /// with `./` or `../` is.
    fn is_relative(&self) -> bool
    {
        starts_relative(&self.0)
    }
}

impl TryFrom<String> for RepoUrl
{
    type Error = String;

    fn try_from(url: String) -> Result<Self, Self::Error>
    {
        RepoUrl::parse(url)
    }
}

/// The root repo's `origin` URL, which relative child repo URLs resolve
/// against.
///
/// Resolution follows git's for relative submodule URLs, with two deliberate
/// differences (ADR 0005). Git prefers the current branch's upstream remote
/// to `origin`; this always uses `origin`, so a manifest gives the same URLs
/// on every branch. Without a remote, git
/// resolves against the root repo's own directory; this fails instead.
pub struct RootUrl(Option<String>);

impl RootUrl
{
    /// Reads the root repo's URL with `origin` if any of `urls` needs it to
    /// resolve. Failing to read it fails every URL: the root repo itself is
    /// broken.
    pub fn read_for<'u>(
        urls: impl IntoIterator<Item = &'u RepoUrl>,
        origin: impl FnOnce() -> Result<Option<String>>
    ) -> Result<RootUrl>
    {
        // Read it only when a relative URL needs it
        Ok(RootUrl(
            if urls.into_iter().any(RepoUrl::is_relative)
            {
                origin()?
            }
            else
            {
                None
            }
        ))
    }

    /// The URL to clone from: an absolute URL as declared, or a relative one
    /// resolved against the root repo's.
    pub fn resolve(&self, url: &RepoUrl) -> Result<String>
    {
        // Keep an absolute URL
        if !url.is_relative()
        {
            return Ok(url.0.clone());
        }

        // Require the root repo's URL, without a trailing separator
        let Some(root_url) = &self.0
        else
        {
            bail!(
                "cannot resolve relative URL '{}': the root repo has no \
                 'origin' remote",
                url.0
            );
        };
        let root_url = root_url.strip_suffix(is_dir_sep).unwrap_or(root_url);

        // Start a relative root URL with `./`, so climbing out of it stays
        // relative
        let root_is_relative = is_relative_path(root_url);
        let mut base = if root_is_relative && !starts_relative(root_url)
        {
            format!("./{root_url}")
        }
        else
        {
            root_url.to_owned()
        };

        // Drop one component of the base per leading `../`, skipping `./`
        let mut path = url.as_str();
        let mut colon_separated = false;
        loop
        {
            if let Some(rest) = strip_dots(path, "..")
            {
                path = rest;
                colon_separated |= chop_last_component(
                    &mut base,
                    root_is_relative
                )
                .with_context(|| {
                    format!(
                        "cannot resolve relative URL '{}' against '{root_url}'",
                        url.0
                    )
                })?;
            }
            else if let Some(rest) = strip_dots(path, ".")
            {
                path = rest;
            }
            else
            {
                break;
            }
        }

        // Join the rest onto the base, without the rest's trailing slash or
        // a leading `./`
        let separator = if colon_separated { ':' } else { '/' };
        let joined = format!("{base}{separator}{path}");
        let joined = if path.ends_with('/')
        {
            &joined[..joined.len() - 1]
        }
        else
        {
            &joined
        };
        Ok(joined.strip_prefix("./").unwrap_or(joined).to_owned())
    }
}

/// Whether `url` starts with `./` or `../`.
fn starts_relative(url: &str) -> bool
{
    strip_dots(url, ".").is_some() || strip_dots(url, "..").is_some()
}

/// `url` without a leading `dots` and directory separator, if it has them.
fn strip_dots<'u>(url: &'u str, dots: &str) -> Option<&'u str>
{
    url.strip_prefix(dots)?.strip_prefix(is_dir_sep)
}

/// Removes the last component of `base`, returning whether a colon rather
/// than a separator delimited it, as in scp-style `host:repo`. `None` when
/// there is nothing left to remove.
fn chop_last_component(base: &mut String, is_relative: bool) -> Option<bool>
{
    // Cut at the last separator, then at the last colon
    if let Some(index) = base.rfind(is_dir_sep)
    {
        base.truncate(index);
        return Some(false);
    }
    if let Some(index) = base.rfind(':')
    {
        base.truncate(index);
        return Some(true);
    }

    // A bare absolute name climbs to the current directory, once
    if is_relative || base == "."
    {
        return None;
    }
    ".".clone_into(base);
    Some(false)
}

/// Whether `url` is a local path rather than a URL or scp-style address:
/// no colon, or a separator before the first one.
fn is_local(url: &str) -> bool
{
    match url.find(':')
    {
        None => true,
        Some(colon) =>
            url.find(is_dir_sep).is_some_and(|slash| slash < colon)
                || has_drive_prefix(url),
    }
}

/// Whether `url` is a local path that is not absolute.
fn is_relative_path(url: &str) -> bool
{
    let is_absolute = url.starts_with(is_dir_sep) || has_drive_prefix(url);
    is_local(url) && !is_absolute
}

/// Whether `path` starts with a Windows drive letter, as in `C:`.
fn has_drive_prefix(path: &str) -> bool
{
    let mut chars = path.chars();
    cfg!(windows)
        && chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.next() == Some(':')
}

/// Git's native directory separators.
pub fn is_dir_sep(c: char) -> bool
{
    c == '/' || (cfg!(windows) && c == '\\')
}

#[cfg(test)]
mod tests
{
    use super::*;
    use anyhow::anyhow;

    fn root_url_of(url: &str) -> RootUrl
    {
        RootUrl(Some(url.to_owned()))
    }

    #[test]
    fn drops_credentials_from_http_urls_only()
    {
        for (url, expected) in [
            ("https://user:token@host/org/x.git", "https://host/org/x.git"),
            ("HTTP://token@host:8080/x", "HTTP://host:8080/x"),
            ("https://a@b@host", "https://host"),
            ("https://host/@scope/x.git", "https://host/@scope/x.git"),
            ("ssh://git@host/x.git", "ssh://git@host/x.git"),
            ("git@host:x.git", "git@host:x.git"),
            ("../x.git", "../x.git")
        ]
        {
            // Act
            let url =
                RepoUrl::parse(url.to_owned()).unwrap().without_credentials();

            // Assert
            assert_eq!(url.as_str(), expected);
        }
    }

    #[test]
    fn reads_the_root_repos_url_only_for_a_relative_url()
    {
        for (url, expected_reads) in
            [("/srv/lib", 0), ("../lib", 1), ("./lib", 1)]
        {
            // Arrange
            let urls = [
                RepoUrl::parse("https://host/lib.git".to_owned()).unwrap(),
                RepoUrl::parse(url.to_owned()).unwrap()
            ];
            let mut reads = 0;

            // Act
            RootUrl::read_for(&urls, || {
                reads += 1;
                Ok(None)
            })
            .unwrap();

            // Assert
            assert_eq!(reads, expected_reads, "{url}");
        }
    }

    #[test]
    fn failing_to_read_the_root_repos_url_fails_the_read()
    {
        // Arrange
        let url = RepoUrl::parse("../lib".to_owned()).unwrap();

        // Act
        let result = RootUrl::read_for([&url], || Err(anyhow!("bad config")));

        // Assert
        assert_eq!(result.err().unwrap().to_string(), "bad config");
    }

    #[test]
    fn resolves_a_relative_url_against_the_root_repos_url()
    {
        for (root_url, url, resolved) in [
            (
                "https://host/org/root.git",
                "../lib.git",
                "https://host/org/lib.git"
            ),
            (
                "https://host/org/root.git/",
                "../lib.git",
                "https://host/org/lib.git"
            ),
            (
                "https://host/org/root.git",
                "../../lib.git",
                "https://host/lib.git"
            ),
            (
                "https://host/org/root.git",
                "./lib.git",
                "https://host/org/root.git/lib.git"
            ),
            ("https://host/org/root.git", "../lib/", "https://host/org/lib"),
            ("https://host/org/root.git", "../", "https://host/org/"),
            ("git@host:org/root.git", "../lib.git", "git@host:org/lib.git"),
            ("git@host:root.git", "../lib.git", "git@host:lib.git"),
            ("/srv/git/root", "../lib", "/srv/git/lib"),
            ("../up/root", "../lib", "../up/lib"),
            ("up/root", "./lib", "up/root/lib"),
            ("root", "../lib", "lib")
        ]
        {
            // Arrange
            let url = RepoUrl::parse(url.to_owned()).unwrap();

            // Act
            let result = root_url_of(root_url).resolve(&url).unwrap();

            // Assert
            assert_eq!(result, resolved, "{root_url} + {url:?}");
        }
    }

    #[test]
    fn keeps_an_absolute_url_as_declared()
    {
        for url in ["git@other:lib.git", "https://host/lib.git", "/srv/lib"]
        {
            // Arrange
            let url = RepoUrl::parse(url.to_owned()).unwrap();

            // Act
            let result = RootUrl(None).resolve(&url).unwrap();

            // Assert
            assert_eq!(result, url.as_str());
        }
    }

    #[test]
    fn fails_to_resolve_a_relative_url_without_a_root_repo_url()
    {
        // Arrange
        let url = RepoUrl::parse("../lib.git".to_owned()).unwrap();

        // Act
        let err = RootUrl(None).resolve(&url).unwrap_err();

        // Assert
        assert_eq!(
            format!("{err:#}"),
            "cannot resolve relative URL '../lib.git': the root repo has no \
             'origin' remote"
        );
    }

    #[test]
    fn fails_to_resolve_a_relative_url_that_climbs_too_far()
    {
        // Arrange
        let url = RepoUrl::parse("../../lib".to_owned()).unwrap();

        // Act
        let err = root_url_of("root").resolve(&url).unwrap_err();

        // Assert
        assert_eq!(
            format!("{err:#}"),
            "cannot resolve relative URL '../../lib' against 'root'"
        );
    }
}
