//! The Releases page's reads against a GitHub-shaped mock API: what the list keeps of
//! each release and file, GitHub's latest release, and notes GitHub writes without
//! saving them.
use super::*;

macro_rules! case {
    ($name:ident, $body:block) => {
        #[test]
        fn $name() {
            isolated("ROCKET_GITHUB_RELEASES_CASE", concat!("github_releases_tests::", stringify!($name)), || $body);
        }
    };
}

type Reply = (u16, String, Vec<(String, String)>);

fn host(api: impl Fn(&Request) -> Reply + Send + 'static) -> (Fixture, Server, ForgeSession, ForgeRepository) {
    let fixture = Fixture::new();
    let server = serve(Box::new(move |r| {
        if r.path.ends_with("/user") {
            return response(r#"{"login":"fixture"}"#);
        }
        api(r)
    }));
    let cfg = config(ForgeProvider::GitHub, server.port);
    let session = fixture.git.forge_session(cfg.clone(), "", TOKEN, &CancellationToken::new()).unwrap();
    let repo = ForgeRepository::new(cfg, "team/sample").unwrap();
    (fixture, server, session, repo)
}

case!(listed_releases_keep_dates_authors_downloads_digests_and_safe_links, {
    let (_fixture, _server, session, repo) = host(|r| {
        assert_eq!(r.method, "GET");
        assert!(r.path.starts_with("/github/repos/team/sample/releases?per_page=30&page=1"), "{}", r.path);
        response(&format!(
            r#"[
              {{"id":42,"tag_name":"v1.4.0","target_commitish":"main","name":"Rocket 1.4","body":null,"draft":true,"prerelease":false,
                "created_at":"2026-12-14T10:00:00Z","published_at":null,"author":{{"login":"mchen"}},
                "html_url":"https://github.com/Team/Sample/releases/tag/untagged-3f1c",
                "assets":[{{"name":"a.zip","size":6,"download_count":0,"digest":"sha256:{}"}}]}},
              {{"id":41,"tag_name":"v1.3.0","target_commitish":"main","name":"","body":"Notes","draft":false,"prerelease":true,
                "created_at":"2026-11-02T10:00:00Z","published_at":"2026-11-02T10:05:00+01:00","author":null,
                "html_url":"https://evil.example/team/sample/releases/tag/v1.3.0",
                "assets":[{{"name":"b.zip","size":7,"download_count":1284,"digest":null}},{{"name":"c.zip","size":8,"digest":"md5:0a1b"}}]}}
            ]"#,
            "ABCDEF0123456789".repeat(4)
        ))
    });
    let (rows, more) = session.github_releases(&repo, 1, &CancellationToken::new()).unwrap();
    assert!(!more, "fewer than a page: no Load more");
    let (draft, pre) = (&rows[0], &rows[1]);
    assert_eq!((draft.author.as_deref(), draft.published), (Some("mchen"), None));
    // 42 days apart; an offset counts, so 10:05+01:00 is 09:05 UTC.
    assert_eq!(draft.created.zip(pre.created).map(|(a, b)| a - b), Some(42 * 86_400));
    assert_eq!(pre.published, pre.created.map(|c| c - 3_300));
    assert_eq!(pre.author, None);
    // GitHub spells the repository its own way; another host's link is dropped.
    assert_eq!(draft.link.as_deref(), Some("https://github.com/Team/Sample/releases/tag/untagged-3f1c"));
    assert_eq!(pre.link, None);
    assert_eq!(draft.assets[0].sha256.as_deref(), Some("abcdef0123456789".repeat(4).as_str()));
    let files: Vec<(&str, u64, Option<&str>)> = pre.assets.iter().map(|a| (a.name.as_str(), a.downloads, a.sha256.as_deref())).collect();
    assert_eq!(files, [("b.zip", 1284, None), ("c.zip", 0, None)]);
    assert_eq!(repo.releases_url(), "https://github.com/team/sample/releases");
    assert_eq!(repo.release_url("release/1.0 rc"), "https://github.com/team/sample/releases/tag/release/1.0%20rc");
});

case!(latest_release_is_its_id_or_none_when_github_has_none, {
    let mode = Arc::new(AtomicUsize::new(0));
    let m = mode.clone();
    let (_fixture, _server, session, repo) = host(move |r| {
        assert_eq!((r.method.as_str(), r.path.as_str()), ("GET", "/github/repos/team/sample/releases/latest"));
        match m.load(Ordering::Acquire) {
            0 => response(r#"{"id":41,"tag_name":"v1.3.0"}"#),
            1 => (404, r#"{"message":"Not Found"}"#.into(), Vec::new()),
            _ => (500, "{}".into(), Vec::new()),
        }
    });
    let c = CancellationToken::new();
    assert_eq!(session.github_latest_release(&repo, &c).unwrap(), Some(41));
    mode.store(1, Ordering::Release);
    assert_eq!(session.github_latest_release(&repo, &c).unwrap(), None);
    mode.store(2, Ordering::Release);
    assert!(session.github_latest_release(&repo, &c).is_err(), "a failed read is not \"no latest release\"");
});

case!(generated_notes_are_read_from_one_post_and_never_carry_the_token, {
    let mode = Arc::new(AtomicUsize::new(0));
    let m = mode.clone();
    let (_fixture, server, session, repo) = host(move |r| {
        assert_eq!((r.method.as_str(), r.path.as_str()), ("POST", "/github/repos/team/sample/releases/generate-notes"));
        if m.load(Ordering::Acquire) == 0 {
            response(r###"{"name":"v1.4.0","body":"## What's Changed\n* Add the list by @mchen in https://github.com/team/sample/pull/7"}"###)
        } else {
            response(&format!(r#"{{"name":"v1.4.0","body":"leaked {TOKEN}"}}"#))
        }
    });
    let c = CancellationToken::new();
    let notes = session.github_release_notes(&repo, "v1.4.0", "main", &c).unwrap();
    assert_eq!(notes.title, "v1.4.0");
    assert!(notes.notes.starts_with("## What's Changed\n* Add the list"), "{:?}", notes.notes);
    let posts: Vec<String> = server.seen.lock().unwrap().iter().filter(|r| r.method == "POST").map(|r| r.body.clone()).collect();
    assert_eq!(posts, [r#"{"tag_name":"v1.4.0","target_commitish":"main"}"#]);
    // Text that holds the session's token is refused, not shown.
    mode.store(1, Ordering::Release);
    assert!(session.github_release_notes(&repo, "v1.4.0", "main", &c).is_err());
    // A tag Git would refuse never reaches GitHub.
    let before = server.seen.lock().unwrap().len();
    assert!(session.github_release_notes(&repo, "bad tag", "main", &c).is_err());
    assert_eq!(server.seen.lock().unwrap().len(), before);
});
