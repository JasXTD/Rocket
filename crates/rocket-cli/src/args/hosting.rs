use super::*;
use crate::hosting::{Action, Options, WriteMode};
use rocket_git::{
    ForgeConfig, ForgeFilter, ForgeKind, ForgeMergeMethod, ForgeProvider, ForgeReviewAction,
    ForgeSearch, ForgeState, GitHubRequest,
};

fn authentication(tail: &Tail, mut config: ForgeConfig) -> Parsed<(ForgeConfig, String)> {
    if let Some(port) = tail.values.get("--fixture-api-port") {
        config = config
            .with_fixture(number(port, 1, 65535)? as u16)
            .map_err(|_| "invalid fixture port")?;
    }
    let token_env = tail.required("--token-env")?;
    if token_env.len() > 128
        || !token_env.ends_with("_TOKEN")
        || !token_env.starts_with(|c: char| c.is_ascii_uppercase())
        || !token_env
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(
            "--token-env requires an uppercase environment variable name ending in _TOKEN; never pass the token itself",
        );
    }
    Ok((config, token_env))
}

pub(super) fn github(verb: &str, mut args: Vec<OsString>) -> Parsed<Options> {
    if args.is_empty() {
        return Err("choose actions run, release create, release upload or release publish");
    }
    let sub = text(&args.remove(0))?;
    let mut flags = vec!["--preview"];
    let mut values = vec![
        "--token-env",
        "--repository",
        "--expect-review",
        "--fixture-api-port",
    ];
    match (verb, sub.as_str()) {
        ("actions", "run") => values.push("--ref"),
        ("release", "create") => {
            flags.push("--prerelease");
            values.extend(["--target", "--title", "--notes", "--notes-file"]);
        }
        ("release", "upload") => (),
        ("release", "publish") => flags.push("--latest"),
        _ => return Err("unknown GitHub subcommand"),
    }
    let (t, pairs) = Tail::parse_repeated(
        args,
        &flags,
        &values,
        (verb == "actions").then_some("--input"),
    )?;
    t.count(if sub == "upload" { 2 } else { 1 })?;
    let mode = write_mode(&t)?;
    let provider = ForgeProvider::GitHub;
    let config = ForgeConfig::new(provider, provider.default_server())
        .map_err(|_| "invalid GitHub server")?;
    let (config, token_env) = authentication(&t, config)?;
    let repository = t.required("--repository")?;
    rocket_git::ForgeRepository::new(config.clone(), &repository)
        .map_err(|_| "provide --repository OWNER/REPO")?;
    let first = &t.positional[0];
    let request = match sub.as_str() {
        "run" => {
            let mut inputs = std::collections::BTreeMap::new();
            for pair in pairs {
                let pair = text(&pair)?;
                let (key, value) = pair.split_once('=').ok_or("--input requires NAME=VALUE")?;
                if key.is_empty() || inputs.insert(key.to_owned(), value.to_owned()).is_some() {
                    return Err("workflow input names must be nonempty and unique");
                }
            }
            GitHubRequest::Run {
                workflow: text(first)?,
                reference: t.required("--ref")?,
                inputs,
            }
        }
        "create" => {
            if t.values.contains_key("--notes") && t.values.contains_key("--notes-file") {
                return Err("choose either --notes or --notes-file");
            }
            let tag = text(first)?;
            GitHubRequest::Create {
                title: t.text("--title")?.unwrap_or_else(|| tag.clone()),
                tag,
                target: t.required("--target")?,
                notes: t.text("--notes")?.unwrap_or_default(),
                prerelease: t.flag("--prerelease"),
            }
        }
        "upload" => GitHubRequest::Upload {
            release_id: number(first, 1, u64::MAX)?,
            file: PathBuf::from(&t.positional[1]),
        },
        "publish" => GitHubRequest::Publish {
            release_id: number(first, 1, u64::MAX)?,
            latest: t.flag("--latest"),
        },
        _ => unreachable!(),
    };
    Ok(Options {
        config,
        token_env,
        username: String::new(),
        repository: Some(repository),
        action: Action::GitHub {
            request: Box::new(request),
            mode,
            notes_file: t.values.get("--notes-file").map(PathBuf::from),
        },
    })
}

pub(super) fn parse(mut args: Vec<OsString>) -> Parsed<Options> {
    if args.is_empty() {
        return Err("hosting requires account, list, pull, create, review or merge");
    }
    let sub = text(&args.remove(0))?;
    let mut values = vec![
        "--provider",
        "--server",
        "--token-env",
        "--username",
        "--api-version",
        "--fixture-api-port",
    ];
    let mut flags = vec![];
    if sub != "account" {
        values.push("--repository");
    }
    match sub.as_str() {
        "account" | "pull" => (),
        "list" => values.extend([
            "--kind",
            "--state",
            "--pages",
            "--search",
            "--author",
            "--assignee",
            "--work-item-state",
        ]),
        "create" => values.extend([
            "--source",
            "--target",
            "--title",
            "--body",
            "--source-repository",
        ]),
        "review" => values.extend(["--action", "--body", "--comments"]),
        "merge" => values.push("--method"),
        _ => return Err("unknown hosting subcommand"),
    }
    if matches!(sub.as_str(), "create" | "review" | "merge") {
        flags.push("--preview");
        values.push("--expect-review");
    }
    let tail = Tail::parse(args, &flags, &values)?;
    let provider =
        ForgeProvider::from_key(&tail.required("--provider")?).ok_or("unknown hosting provider")?;
    let server = tail
        .text("--server")?
        .unwrap_or_else(|| provider.default_server().into());
    let mut config = ForgeConfig::new(provider, &server)
        .map_err(|_| "invalid HTTPS hosting server; see --help")?;
    if let Some(version) = tail.text("--api-version")? {
        config = config
            .with_azure_api_version(&version)
            .map_err(|_| "invalid Azure Server API version")?;
    }
    let (config, token_env) = authentication(&tail, config)?;
    let repository = tail.text("--repository")?;
    if sub != "account" && repository.as_ref().is_none_or(String::is_empty) {
        return Err("--repository requires the hosting project path");
    }
    let action = match sub.as_str() {
        "account" => {
            tail.count(0)?;
            Action::Account
        }
        "list" => {
            tail.count(0)?;
            let kind = match tail.text("--kind")?.as_deref().unwrap_or("pulls") {
                "pulls" => ForgeKind::Pulls,
                "issues" => ForgeKind::Issues,
                _ => return Err("--kind must be pulls or issues"),
            };
            let state = match tail.text("--state")?.as_deref().unwrap_or("open") {
                "open" => ForgeState::Open,
                "closed" => ForgeState::Closed,
                "all" => ForgeState::All,
                _ => return Err("--state must be open, closed or all"),
            };
            let filter = ForgeFilter {
                kind,
                state,
                work_item_state: tail.text("--work-item-state")?.unwrap_or_default(),
                search: ForgeSearch {
                    text: tail.text("--search")?.unwrap_or_default(),
                    author: tail.text("--author")?.unwrap_or_default(),
                    assignee: tail.text("--assignee")?.unwrap_or_default(),
                },
                reviewers: false,
            };
            if !filter.search.is_empty() {
                filter
                    .search
                    .validate_for(provider)
                    .map_err(|_| "invalid or unsupported hosting search filter")?;
            }
            if !filter.work_item_state.is_empty()
                && (!provider.is_azure() || kind != ForgeKind::Issues)
            {
                return Err("--work-item-state is only for Azure issues");
            }
            let pages = tail
                .values
                .get("--pages")
                .map(|v| number(v, 1, 20))
                .transpose()?
                .unwrap_or(1) as u32;
            Action::List { filter, pages }
        }
        "pull" => {
            tail.count(1)?;
            Action::Pull(number(&tail.positional[0], 1, u32::MAX as u64)?)
        }
        "create" => {
            tail.count(0)?;
            Action::Create {
                source: tail.required("--source")?,
                target: tail.required("--target")?,
                title: tail.required("--title")?,
                body: tail.text("--body")?.unwrap_or_default(),
                source_repository: tail.text("--source-repository")?,
                mode: write_mode(&tail)?,
            }
        }
        "review" => {
            tail.count(1)?;
            let action = match tail.required("--action")?.as_str() {
                "comment" => ForgeReviewAction::Comment,
                "approve" => ForgeReviewAction::Approve,
                "request-changes" => ForgeReviewAction::RequestChanges,
                _ => return Err("--action must be comment, approve or request-changes"),
            };
            Action::Review {
                number: number(&tail.positional[0], 1, u32::MAX as u64)?,
                action,
                body: tail.text("--body")?.unwrap_or_default(),
                comments: tail.values.get("--comments").map(PathBuf::from),
                mode: write_mode(&tail)?,
            }
        }
        "merge" => {
            tail.count(1)?;
            let method = match tail.required("--method")?.as_str() {
                "merge" => ForgeMergeMethod::Merge,
                "squash" => ForgeMergeMethod::Squash,
                "rebase" => ForgeMergeMethod::Rebase,
                _ => return Err("--method must be merge, squash or rebase"),
            };
            Action::Merge {
                number: number(&tail.positional[0], 1, u32::MAX as u64)?,
                method,
                mode: write_mode(&tail)?,
            }
        }
        _ => unreachable!(),
    };
    Ok(Options {
        config,
        token_env,
        username: tail.text("--username")?.unwrap_or_default(),
        repository,
        action,
    })
}
fn write_mode(t: &Tail) -> Parsed<WriteMode> {
    match (t.flag("--preview"), t.text("--expect-review")?) {
        (true, None) => Ok(WriteMode::Preview),
        (false, Some(pin)) if pin.len() == 64 && pin.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Ok(WriteMode::Submit(pin.to_ascii_lowercase()))
        }
        _ => Err("hosting writes require exactly one of --preview or --expect-review SHA256"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn github_writes_require_scope_and_one_review_and_reject_unsupported_options() {
        let parse = |v: &[&str]| crate::args::parse(v.iter().map(OsString::from).collect());
        let scope = ["--repository", "acme/demo", "--token-env", "CI_TOKEN"];
        let pin = "a".repeat(64);
        for cmd in [
            &["actions", "run", "mac.yml", "--ref", "main"][..],
            &["release", "create", "v1", "--target", "main"],
            &["release", "upload", "10", "build.zip"],
            &["release", "publish", "10"],
        ] {
            assert!(parse(&[cmd, &scope].concat()).is_err());
            assert!(parse(&[cmd, &["--preview"]].concat()).is_err());
            assert!(parse(&[cmd, &scope, &["--preview"]].concat()).is_ok());
            assert!(parse(&[cmd, &scope, &["--expect-review", &pin]].concat()).is_ok());
            assert!(
                parse(&[cmd, &scope, &["--preview", "--expect-review", &pin]].concat()).is_err()
            );
            assert!(
                parse(
                    &[
                        cmd,
                        &scope,
                        &["--preview", "--server", "https://example.org"]
                    ]
                    .concat()
                )
                .is_err()
            );
        }
        for cmd in [
            &[
                "actions", "run", "mac.yml", "--ref", "main", "--input", "x=1", "--input", "x=2",
            ][..],
            &[
                "actions", "run", "mac.yml", "--ref", "main", "--input", "missing",
            ],
            &[
                "release",
                "create",
                "v1",
                "--target",
                "main",
                "--notes",
                "n",
                "--notes-file",
                "f",
            ],
            &["release", "create", "v1", "--target", "main", "--publish"],
            &["release", "upload", "1", "build.zip", "--clobber"],
            &["release", "publish", "0"],
        ] {
            assert!(parse(&[cmd, &scope, &["--preview"]].concat()).is_err());
        }
    }

    #[test]
    fn github_inputs_keep_equals_and_literal_option_values() {
        let parse = |v: &[&str]| {
            let args = v
                .iter()
                .chain(
                    [
                        "--repository",
                        "acme/demo",
                        "--token-env",
                        "CI_TOKEN",
                        "--preview",
                    ]
                    .iter(),
                )
                .map(OsString::from)
                .collect();
            crate::args::parse(args).unwrap()
        };
        let run = parse(&[
            "actions",
            "run",
            "88",
            "--ref",
            "main",
            "--input",
            "first=1=2",
            "--input",
            "empty=",
        ]);
        let Command::Hosting(Options {
            action: Action::GitHub { request, .. },
            ..
        }) = run.command
        else {
            panic!()
        };
        let GitHubRequest::Run { inputs, .. } = *request else {
            panic!()
        };
        assert_eq!(inputs["first"], "1=2");
        assert_eq!(inputs["empty"], "");
        let create = parse(&[
            "release", "create", "v1", "--target", "main", "--notes", "--json",
        ]);
        assert!(!create.json);
        assert_eq!(create.command.label(), "release-create-preview");
    }

    fn parsed(extra: &[&str]) -> Parsed<crate::args::Options> {
        let mut args = vec![
            "hosting",
            "--provider",
            "gitlab",
            "--token-env",
            "REVIEW_TOKEN",
        ];
        args.extend(extra);
        crate::args::parse(args.into_iter().map(Into::into).collect())
    }
    #[test]
    fn hosting_commands_require_explicit_scope_credentials_and_write_pins() {
        assert!(parsed(&["account"]).is_err()); // command comes first, flags after it
        let parse = |v: &[&str]| crate::args::parse(v.iter().map(OsString::from).collect());
        let common = [
            "--provider",
            "gitlab",
            "--token-env",
            "REVIEW_TOKEN",
            "--repository",
            "team/資料",
        ];
        for command in [
            vec!["hosting", "list"],
            vec!["hosting", "pull", "42"],
            vec![
                "hosting",
                "review",
                "42",
                "--action",
                "comment",
                "--body",
                "hello",
                "--preview",
            ],
            vec!["hosting", "merge", "42", "--method", "squash", "--preview"],
        ] {
            let mut args = command;
            args.extend(common);
            assert!(parse(&args).is_ok(), "{args:?}");
        }
        for tail in [
            vec!["--action", "comment", "--body", "hello"],
            vec!["--action", "comment", "--preview", "--expect-review", "bad"],
            vec!["--action", "unexpected", "--preview"],
            vec![
                "--action",
                "comment",
                "--preview",
                "--password",
                "not-accepted",
            ],
        ] {
            let mut args = vec!["hosting", "review", "42"];
            args.extend(common);
            args.extend(tail);
            assert!(parse(&args).is_err());
        }
        for name in [
            "PATH",
            "_TOKEN",
            "lower_TOKEN",
            "AUTH-TOKEN",
            "AUTH_TOKEN=secret",
        ] {
            assert!(
                parse(&[
                    "hosting",
                    "account",
                    "--provider",
                    "gitlab",
                    "--token-env",
                    name
                ])
                .is_err()
            );
        }
        let v = parse(&[
            "hosting",
            "review",
            "42",
            "--provider",
            "gitlab",
            "--token-env",
            "REVIEW_TOKEN",
            "--repository",
            "team/repo",
            "--action",
            "comment",
            "--body",
            "--json",
            "--preview",
        ])
        .unwrap();
        assert!(!v.json);
    }
}
