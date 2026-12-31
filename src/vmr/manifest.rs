use super::RepoUrl;
use anyhow::{Result, bail};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path};
use std::{fmt, mem};
use toml::Spanned;
use toml_edit::{DocumentMut, Item, Table, value};

/// The `.gitvmr` manifest: the child repos the root repo declares.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct Manifest
{
    declarations: Vec<Declaration>,
    warnings: Vec<String>
}

/// One child repo as the manifest declares it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Declaration
{
    pub name: String,
    pub path: RepoPath,
    /// Where to clone it from. A child repo without one is a member like any
    /// other, but clones of the VMR lack it.
    pub url: Option<RepoUrl>
}

impl Declaration
{
    /// How a command reports declaring the child repo.
    pub fn announcement(&self) -> String
    {
        let without_url =
            if self.url.is_none() { " without a URL" } else { "" };
        format!("Declared '{}'{without_url}", self.path)
    }
}

impl Manifest
{
    pub fn parse(text: &str) -> Result<Manifest>
    {
        // Parse TOML
        let raw: RawManifest = toml::from_str(text)?;
        let warnings = unknown_keys(text)?
            .into_iter()
            .map(|key| format!("ignoring unknown key '{key}' in .gitvmr"))
            .collect();

        // Check for duplicate paths in file order, so the later declaration
        // is the one reported
        let mut entries = raw.repo.into_iter().collect::<Vec<_>>();
        entries.sort_by_key(|(_, raw)| raw.path.span().start);
        let mut declared_by = HashMap::new();
        for (name, raw) in &entries
        {
            let path = raw.path.get_ref();
            if let Some(first) = declared_by.insert(path, name)
            {
                bail!(
                    "line {}: path '{path}' is already declared by '{first}'",
                    line_of(text, raw.path.span().start)
                );
            }
        }

        // Build declarations sorted by path
        let mut declarations = entries
            .into_iter()
            .map(|(name, raw)| Declaration {
                name,
                path: raw.path.into_inner(),
                url: raw.url
            })
            .collect::<Vec<_>>();
        declarations.sort_by(|a, b| a.path.cmp(&b.path));

        Ok(Manifest { declarations, warnings })
    }

    /// The manifest with another warning to raise about it.
    pub fn with_warning(mut self, warning: String) -> Manifest
    {
        self.warnings.push(warning);
        self
    }

    /// Warnings about the manifest that do not stop it from being used.
    pub fn warnings(&self) -> &[String]
    {
        &self.warnings
    }

    /// The declarations, sorted by path.
    pub fn declarations(&self) -> &[Declaration]
    {
        &self.declarations
    }
}

/// The dotted names of the keys in the manifest `text` that git-vmr does not
/// know. They are no error, so that a key added by a later version does not
/// lock out this one.
fn unknown_keys(text: &str) -> Result<Vec<String>>
{
    // Collect the top-level ones
    let document: toml::Table = toml::from_str(text)?;
    let mut unknown = document
        .keys()
        .filter(|key| *key != "repo")
        .cloned()
        .collect::<Vec<_>>();

    // Collect those in each declaration
    let declarations =
        document.get("repo").and_then(toml::Value::as_table).into_iter();
    for (name, declaration) in declarations.flatten()
    {
        let keys =
            declaration.as_table().into_iter().flat_map(toml::Table::keys);
        unknown.extend(
            keys.filter(|key| !["path", "url"].contains(&key.as_str()))
                .map(|key| format!("repo.{name}.{key}"))
        );
    }

    Ok(unknown)
}

/// The 1-based line of a byte offset in `text`.
fn line_of(text: &str, offset: usize) -> usize
{
    text[..offset].matches('\n').count() + 1
}

/// Manifest text under edit. Edits go through `toml_edit` rather than
/// re-serializing a parsed manifest, so the comments and formatting of a
/// hand-edited, committed file survive.
pub struct ManifestEditor
{
    document: DocumentMut,
    /// Whether lines end in CRLF, which `document` holds as LF.
    crlf: bool
}

impl ManifestEditor
{
    /// An empty manifest.
    pub fn new() -> Self
    {
        ManifestEditor::with_repo_table(DocumentMut::new(), false)
    }

    /// The manifest `text`, which must be valid TOML.
    pub fn parse(text: &str) -> Result<Self>
    {
        // Take the line endings from the first line
        let crlf = text
            .split_inclusive('\n')
            .next()
            .is_some_and(|line| line.ends_with("\r\n"));
        let text = if crlf { &text.replace("\r\n", "\n") } else { text };

        Ok(ManifestEditor::with_repo_table(text.parse()?, crlf))
    }

    /// Makes `repo` a table to add `[repo.<name>]` tables under, whether
    /// `document` lacks it or spells it inline or with dotted keys.
    fn with_repo_table(mut document: DocumentMut, crlf: bool) -> Self
    {
        // Convert it to a table
        let repos = document.entry("repo").or_insert(Item::None);
        let has_header =
            repos.as_table().is_some_and(|repos| !repos.is_dotted());
        if !repos.is_table()
        {
            let converted = mem::take(repos).into_table().unwrap_or_default();
            *repos = Item::Table(converted);
        }

        // Write no `[repo]` header that was not there, unless it holds
        // something itself, so an empty manifest is an empty file
        if !has_header && let Some(repos) = repos.as_table_mut()
        {
            repos.set_implicit(true);
            repos.set_dotted(false);
        }

        ManifestEditor { document, crlf }
    }

    /// Adds a `[repo.<name>]` table declaring a child repo, before the first
    /// one whose name sorts after it. In name order, branches that each
    /// declare a repo often merge without a conflict; at the end of the file
    /// they never would.
    pub fn declare(&mut self, declaration: &Declaration)
    {
        // Build table
        let mut table = Table::new();
        table.insert("path", value(declaration.path.as_str()));
        if let Some(url) = &declaration.url
        {
            table.insert("url", value(url.as_str()));
        }

        // Find the one to go before
        let order = self.tables();
        let next = order.iter().position(|(_, name)| *name > declaration.name);

        // Separate it from the table before it with a blank line. The first
        // table takes over the comment heading the file, which is all there is
        // of a file that declares nothing
        let prefix = match next
        {
            Some(0) => self.take_heading(&order[0].1),
            _ if self.is_empty() =>
            {
                let heading = self.trailing();
                self.document.set_trailing("");
                match heading.trim_end_matches('\n')
                {
                    "" => String::new(),
                    heading => format!("{heading}\n\n")
                }
            }
            _ => "\n".to_owned()
        };
        table.decor_mut().set_prefix(prefix);

        // Make room for it, or put it after everything else
        let document = self.document.as_table_mut();
        let position = match next
        {
            Some(next) => order[next].0,
            None => last_position(document) + 1
        };
        shift_positions(document, position);
        table.set_position(Some(position));

        // Add it under `[repo]`
        self.repos().insert(&declaration.name, Item::Table(table));
    }

    /// Removes the table declaring the child repo at `path`.
    pub fn undeclare(&mut self, path: &str)
    {
        // Find it
        let name = self.repos().iter().find_map(|(name, declaration)| {
            let declared = declaration.get("path").and_then(Item::as_str);
            (declared == Some(path)).then(|| name.to_owned())
        });
        let Some(name) = name
        else
        {
            return;
        };

        // Hand the comment heading the file to the next table, or leave it
        // to the end of the file
        let order = self.tables();
        if order.first().is_some_and(|(_, first)| *first == name)
        {
            let heading = self.take_heading(&name);
            match order.get(1)
            {
                Some((_, next)) =>
                {
                    let prefix = self.prefix(next);
                    let own = prefix.trim_start_matches('\n');
                    self.set_prefix(next, format!("{heading}{own}"));
                }
                None =>
                {
                    let text = format!("{heading}{}", self.trailing());
                    let text = match text.trim_end_matches('\n')
                    {
                        "" => String::new(),
                        text => format!("{text}\n")
                    };
                    self.document.set_trailing(text);
                }
            }
        }

        // Remove it
        self.repos().remove(&name);
    }

    /// Takes the comment that heads the file from its first table, `name`:
    /// everything up to the last blank line before it. A comment directly
    /// above the table describes that table, so it stays.
    fn take_heading(&mut self, name: &str) -> String
    {
        // Split the text before the table
        let prefix = self.prefix(name);
        let after_blank = match prefix.rfind("\n\n")
        {
            Some(blank) => blank + 2,
            None => usize::from(prefix.starts_with('\n'))
        };
        let (heading, own) = prefix.split_at(after_blank);

        // Leave a blank line and the table's own comment
        self.set_prefix(name, format!("\n{own}"));
        heading.to_owned()
    }

    /// The comments that end the file.
    fn trailing(&self) -> String
    {
        self.document.trailing().as_str().unwrap_or_default().to_owned()
    }

    /// The names of the child repos declared by a table of their own, and the
    /// positions of those tables, in file order.
    fn tables(&mut self) -> Vec<(isize, String)>
    {
        let mut tables = self
            .repos()
            .iter()
            .filter_map(|(name, item)| {
                Some((item.as_table()?.position()?, name.to_owned()))
            })
            .collect::<Vec<_>>();
        tables.sort();
        tables
    }

    /// The text between the table `name` and what precedes it.
    fn prefix(&mut self, name: &str) -> String
    {
        self.repos()
            .get(name)
            .and_then(Item::as_table)
            .and_then(|table| table.decor().prefix()?.as_str())
            .unwrap_or_default()
            .to_owned()
    }

    /// Sets the text between the table `name` and what precedes it.
    fn set_prefix(&mut self, name: &str, prefix: String)
    {
        if let Some(table) =
            self.repos().get_mut(name).and_then(Item::as_table_mut)
        {
            table.decor_mut().set_prefix(prefix);
        }
    }

    fn repos(&mut self) -> &mut Table
    {
        self.document["repo"]
            .as_table_mut()
            .expect("the repo table is created with the editor")
    }

    /// Whether the manifest declares no child repos.
    fn is_empty(&self) -> bool
    {
        self.document["repo"].as_table().is_none_or(Table::is_empty)
    }
}

/// The position in the file of the last table under `table`, itself included.
fn last_position(table: &Table) -> isize
{
    table
        .iter()
        .filter_map(|(_, item)| item.as_table())
        .map(last_position)
        .chain(table.position())
        .max()
        .unwrap_or_default()
}

/// Moves every table under `table` at or after `from` one position down.
fn shift_positions(table: &mut Table, from: isize)
{
    for (_, item) in table.iter_mut()
    {
        if let Some(inner) = item.as_table_mut()
        {
            if let Some(position) = inner.position()
                && position >= from
            {
                inner.set_position(Some(position + 1));
            }
            shift_positions(inner, from);
        }
    }
}

impl fmt::Display for ManifestEditor
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result
    {
        // Put back the line endings the file had
        let text = self.document.to_string();
        f.write_str(&if self.crlf { text.replace('\n', "\r\n") } else { text })
    }
}

#[derive(Deserialize)]
struct RawManifest
{
    #[serde(default)]
    repo: BTreeMap<String, RawDeclaration>
}

#[derive(Deserialize)]
struct RawDeclaration
{
    path: Spanned<RepoPath>,
    url: Option<RepoUrl>
}

/// A child repo path: a single directory name directly under the VMR
/// root, never one the root repo or git-vmr reserves.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(try_from = "String")]
pub struct RepoPath(String);

impl RepoPath
{
    pub fn parse(path: String) -> Result<RepoPath, String>
    {
        // Check for one normal component, with no separator of either kind
        let mut components = Path::new(&path).components();
        let single_name = matches!(
            (components.next(), components.next()),
            (Some(Component::Normal(_)), None)
        ) && !path.contains(['/', '\\']);

        // Reject anything else, and the reserved names
        if !single_name || is_reserved(&path)
        {
            return Err(format!(
                "path '{path}' must be a single directory name, other than \
                 '.git' or '.gitvmr'"
            ));
        }

        // Git would take it for an option
        if path.starts_with('-')
        {
            return Err(format!("path '{path}' must not start with '-'"));
        }

        Ok(RepoPath(path))
    }

    pub fn as_str(&self) -> &str
    {
        &self.0
    }
}

/// Whether some file system takes `name` for `.git` or `.gitvmr`: they can
/// ignore case, and Windows also ignores trailing dots and spaces, reads what
/// follows a colon as a stream of the file, and gives `.git` a short name.
fn is_reserved(name: &str) -> bool
{
    let name = name.split(':').next().unwrap_or_default();
    let name = name.trim_end_matches(['.', ' ']);
    [".git", ".gitvmr", "git~1"]
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved))
}

impl TryFrom<String> for RepoPath
{
    type Error = String;

    fn try_from(path: String) -> Result<Self, Self::Error>
    {
        RepoPath::parse(path)
    }
}

impl fmt::Display for RepoPath
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result
    {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    fn declaration(name: &str, path: &str, url: &str) -> Declaration
    {
        Declaration {
            name: name.to_owned(),
            path: RepoPath::parse(path.to_owned()).unwrap(),
            url: Some(RepoUrl::parse(url.to_owned()).unwrap())
        }
    }

    #[test]
    fn parses_declarations_sorted_by_path()
    {
        // Act
        let manifest = Manifest::parse(
            "[repo.zeta]\npath = \"a\"\nurl = \"git://host/zeta.git\"\n\n\
             [repo.alpha]\npath = \"b\"\nurl = \"../alpha.git\"\n"
        )
        .unwrap();

        // Assert
        assert_eq!(manifest.declarations(), [
            declaration("zeta", "a", "git://host/zeta.git"),
            declaration("alpha", "b", "../alpha.git")
        ]);
    }

    #[test]
    fn rejects_a_path_that_is_not_a_single_directory_name()
    {
        for path in [
            "a/b",
            "",
            ".",
            "..",
            ".git",
            ".gitvmr",
            "/abs",
            "a\\b",
            ".GIT",
            ".git. .",
            "GIT~1",
            ".git::$INDEX_ALLOCATION"
        ]
        {
            // Act
            let err = Manifest::parse(&format!(
                "[repo.x]\nurl = \"u\"\npath = '{path}'\n"
            ))
            .unwrap_err();

            // Assert
            let message = format!("{err:#}");
            assert!(message.contains("line 3"), "{path}: {message}");
            assert!(
                message.contains("must be a single directory name"),
                "{path}: {message}"
            );
        }
    }

    #[test]
    fn rejects_an_empty_url()
    {
        // Act
        let err = Manifest::parse("[repo.x]\npath = \"x\"\nurl = \"\"\n")
            .unwrap_err();

        // Assert
        let message = format!("{err:#}");
        assert!(message.contains("line 3"), "{message}");
        assert!(message.contains("url must not be empty"), "{message}");
    }

    #[test]
    fn rejects_a_path_or_url_that_git_would_take_for_an_option()
    {
        for (declaration, message) in [
            ("url = 'u'\npath = '-x'", "path '-x' must not start with '-'"),
            ("path = 'x'\nurl = '--x=y'", "url must not start with '-'")
        ]
        {
            // Act
            let err = Manifest::parse(&format!("[repo.x]\n{declaration}\n"))
                .unwrap_err();

            // Assert
            let error = format!("{err:#}");
            assert!(error.contains("line 3"), "{error}");
            assert!(error.contains(message), "{error}");
        }
    }

    #[test]
    fn a_declaration_without_a_url_round_trips()
    {
        // Arrange
        let mut editor = ManifestEditor::new();
        editor.declare(&Declaration {
            url: None,
            ..declaration("scratch", "scratch", "unused")
        });

        // Act
        let text = editor.to_string();
        let manifest = Manifest::parse(&text).unwrap();

        // Assert
        assert_eq!(text, "[repo.scratch]\npath = \"scratch\"\n");
        assert_eq!(manifest.declarations()[0].url, None);
    }

    #[test]
    fn editor_adds_to_and_removes_from_every_spelling_of_the_repo_table()
    {
        for text in [
            "",
            "# Services\n[repo.api] # main\npath = \"api\"\n# end\n",
            "[repo]\n[repo.api]\npath = \"api\"\n",
            "[repo]\napi = { path = \"api\" }\n",
            "[repo]\napi.path = \"api\"\n",
            "repo.api.path = \"api\"\n",
            "repo = { api = { path = \"api\" } }\n"
        ]
        {
            // Arrange
            let mut editor = ManifestEditor::parse(text).unwrap();
            let before = Manifest::parse(text).unwrap();

            // Act: declare a child repo, then undeclare the first one
            editor.declare(&declaration("web", "web", "../web.git"));
            let declared = Manifest::parse(&editor.to_string()).unwrap();
            editor.undeclare("api");
            let undeclared = Manifest::parse(&editor.to_string()).unwrap();

            // Assert
            let web = declaration("web", "web", "../web.git");
            let mut expected = before.declarations;
            expected.push(web.clone());
            assert_eq!(declared.declarations, expected, "{text}");
            assert_eq!(undeclared.declarations, [web], "{text}");
        }
    }

    #[test]
    fn editor_keeps_the_text_it_does_not_edit()
    {
        // Arrange
        let api = "[repo.api]\npath = \"api\"\n";
        let web = "# The site\n[repo.web]\npath   =   'web' # odd spacing\n";
        let mut editor =
            ManifestEditor::parse(&format!("{api}\n{web}")).unwrap();

        // Act
        editor.undeclare("api");

        // Assert
        assert_eq!(editor.to_string(), web);
    }

    #[test]
    fn warns_about_unknown_keys()
    {
        // Act
        let manifest = Manifest::parse(
            "version = 2\n[repo.x]\npath = \"x\"\nulr = \"u\"\n"
        )
        .unwrap();

        // Assert
        assert_eq!(manifest.declarations()[0].path.as_str(), "x");
        assert_eq!(manifest.warnings(), [
            "ignoring unknown key 'version' in .gitvmr",
            "ignoring unknown key 'repo.x.ulr' in .gitvmr"
        ]);
    }

    #[test]
    fn editor_declares_in_name_order()
    {
        // Arrange: one comment heads the file, the others describe a repo
        let mut editor = ManifestEditor::parse(
            "# Our repos\n\n# The API\n[repo.api]\npath = \"api\"\n\n\
             # The site\n[repo.web]\npath = \"web\"\n"
        )
        .unwrap();

        // Act
        for name in ["zed", "docs", "aaa"]
        {
            editor.declare(&Declaration {
                name: name.to_owned(),
                path: RepoPath::parse(name.to_owned()).unwrap(),
                url: None
            });
        }

        // Assert
        assert_eq!(
            editor.to_string(),
            "# Our repos\n\n[repo.aaa]\npath = \"aaa\"\n\n\
             # The API\n[repo.api]\npath = \"api\"\n\n\
             [repo.docs]\npath = \"docs\"\n\n\
             # The site\n[repo.web]\npath = \"web\"\n\n\
             [repo.zed]\npath = \"zed\"\n"
        );
    }

    #[test]
    fn editor_keeps_the_heading_comment_and_repo_header()
    {
        let api = "[repo.api]\npath = \"api\"\n";
        let web = "[repo.web]\npath = \"web\"\n";
        for (before, undeclared, after) in [
            // The heading goes to the next table, or stays alone
            (
                format!("# Ours\n\n# The API\n{api}\n# Site\n{web}"),
                vec!["api"],
                format!("# Ours\n\n# Site\n{web}")
            ),
            (
                format!("# Ours\n\n{api}\n{web}# End\n"),
                vec!["api", "web"],
                "# Ours\n\n# End\n".to_owned()
            ),
            (format!("# Ours\n\n{api}"), vec!["api"], "# Ours\n".to_owned()),
            // A header the user wrote stays
            (
                format!("# Ours\n[repo]\n\n{api}\n{web}"),
                vec!["api"],
                format!("# Ours\n[repo]\n\n{web}")
            ),
            (format!("[repo]\n\n{api}"), vec!["api"], "[repo]\n".to_owned())
        ]
        {
            // Arrange
            let mut editor = ManifestEditor::parse(&before).unwrap();

            // Act
            for path in undeclared
            {
                editor.undeclare(path);
            }

            // Assert
            assert_eq!(editor.to_string(), after, "{before}");
        }
    }

    #[test]
    fn editor_declares_below_a_repo_header()
    {
        // Arrange
        let mut editor = ManifestEditor::parse(
            "# Ours\n[repo]\n\n[repo.web]\npath = \"web\"\n"
        )
        .unwrap();

        // Act
        editor.declare(&declaration("api", "api", "../api.git"));

        // Assert
        assert_eq!(
            editor.to_string(),
            "# Ours\n[repo]\n\n[repo.api]\npath = \"api\"\n\
             url = \"../api.git\"\n\n[repo.web]\npath = \"web\"\n"
        );
    }

    #[test]
    fn editor_declares_the_first_repo_below_the_heading_comment()
    {
        for heading in ["# Ours", "# Ours\n", "# Ours\n\n"]
        {
            // Arrange
            let mut editor = ManifestEditor::parse(heading).unwrap();

            // Act
            editor.declare(&Declaration {
                url: None,
                ..declaration("api", "api", "unused")
            });

            // Assert
            assert_eq!(
                editor.to_string(),
                "# Ours\n\n[repo.api]\npath = \"api\"\n"
            );
        }
    }

    #[test]
    fn editor_keeps_crlf_line_endings()
    {
        // Arrange
        let mut editor = ManifestEditor::parse(
            "# Ours\r\n\r\n[repo.api]\r\npath = 'api'\r\n"
        )
        .unwrap();

        // Act
        editor.declare(&declaration("web", "web", "../web.git"));

        // Assert
        assert_eq!(
            editor.to_string(),
            "# Ours\r\n\r\n[repo.api]\r\npath = 'api'\r\n\r\n\
             [repo.web]\r\npath = \"web\"\r\nurl = \"../web.git\"\r\n"
        );
    }

    #[test]
    fn rejects_duplicate_paths_at_the_later_declaration()
    {
        // Act
        let err = Manifest::parse(
            "[repo.a]\npath = \"x\"\nurl = \"u\"\n\n\
             [repo.b]\npath = \"x\"\nurl = \"v\"\n"
        )
        .unwrap_err();

        // Assert
        assert_eq!(
            format!("{err:#}"),
            "line 6: path 'x' is already declared by 'a'"
        );
    }

    #[test]
    fn editor_writes_declarations_that_parse_back()
    {
        // Arrange
        let mut editor = ManifestEditor::new();

        // Act
        editor.declare(&declaration("lib.foo", "foo", "../foo.git"));
        editor.declare(&declaration("bar", "bar", "git@host:bar.git"));

        // Assert
        let text = editor.to_string();
        assert_eq!(
            text,
            "[repo.bar]\npath = \"bar\"\nurl = \"git@host:bar.git\"\n\n\
             [repo.\"lib.foo\"]\npath = \"foo\"\nurl = \"../foo.git\"\n"
        );
        assert_eq!(Manifest::parse(&text).unwrap().declarations(), [
            declaration("bar", "bar", "git@host:bar.git"),
            declaration("lib.foo", "foo", "../foo.git")
        ]);
    }
}
