//! Tests of crate::digest_session with a fake GitHub (NeoTech/agent-swarm#634): the same answers as the calls of before, the number of requests, what is read again, and the stop at a rate limit.

use std::sync::atomic::Ordering;

use super::*;
use crate::digest::{run_env, run_session};
use crate::digest_github::list_open_prs;
use crate::digest_live::unchanged;
use crate::digest_session_fake::{head, review, Note, World, NOW, REPO};
use crate::release::TempDir;

const LISTS: [&[&str]; 4] = [
    &[],
    &["--help-wanted", "--agent", "w9"],
    &["--riders", "--author", "qsmits"],
    &["--riders", "--all-authors"],
];

fn store(dir: &std::path::Path) -> Store {
    let path = dir.to_string_lossy().into_owned();
    let env = move |key: &str| (key == crate::digest_cache::ENV_CACHE).then(|| path.clone());
    Store::open(&env, "scope")
}

/// One run in a new process: its answer and its number of requests.
fn run(world: &World, dir: &std::path::Path, args: &[&str]) -> (Result<String, CoorError>, usize) {
    let raw = |args: &[String]| world.raw(args);
    let clock = || world.now();
    let open = |_: &str| store(dir);
    let session = Session::new(&raw, &clock, &open);
    // Without an agent id in the settings of the user who runs the tests.
    let home = dir.join("home").to_string_lossy().into_owned();
    let env = move |key: &str| (key == "COOR_HOME").then(|| home.clone());
    let answer = run_session(&words(args), &session, &env);
    (answer, session.used().unwrap_or(0))
}

/// The answer of the calls of before #634, which each read GitHub.
fn before(world: &World, args: &[&str]) -> String {
    before_calls(world, args).0
}

/// The answer of before #634 and the number of its calls.
fn before_calls(world: &World, args: &[&str]) -> (String, usize) {
    let gh = |args: &[String]| {
        let reply = world.raw(args)?;
        reply.failed.map_or(Ok(reply.text), Err)
    };
    let answer = run_env(&words(args), &gh, world.now(), &|_| {
        Some("/nonexistent".into())
    });
    let calls = world.calls().len();
    (answer.expect("the answer of before"), calls)
}

fn later(world: &World, seconds: i64) {
    world.now.fetch_add(seconds, Ordering::SeqCst);
}

fn diffs(calls: &[String]) -> usize {
    calls.iter().filter(|call| call.contains(".diff ")).count()
}

/// Done means 5, and 1: 80 open PRs, nothing changed.
#[test]
fn a_second_digest_of_80_prs_needs_at_most_5_requests_and_no_diff() {
    for args in &LISTS[..2] {
        let (world, dir) = (World::new(80), TempDir::new().unwrap());
        let old = before(&world, args);
        let (first, cold) = run(&world, &dir.path, args);
        assert_eq!(first.unwrap(), old, "{args:?}");
        let calls = world.calls();
        assert_eq!(calls.len(), cold, "each start is one request here");
        assert!(diffs(&calls) > 20, "{args:?}: {}", diffs(&calls));

        later(&world, 3600);
        let old = before(&world, args);
        let (second, used) = run(&world, &dir.path, args);
        assert_eq!(second.unwrap(), old, "{args:?}");
        let calls = world.calls();
        assert!(used <= 5 && calls.len() == used, "{used}: {calls:#?}");
        assert_eq!(diffs(&calls), 0);

        // A different agent in the same minute reads nothing again. (The
        // search for a red main of --help-wanted is always read.)
        later(&world, 30);
        let (_, used) = run(&world, &dir.path, args);
        assert!(used <= 1, "{:#?}", world.calls());
    }
}

/// The rules do not change: each list has the answer of before.
#[test]
fn each_list_is_the_same_as_before_with_a_cold_and_a_warm_cache() {
    let (world, dir) = (World::new(45), TempDir::new().unwrap());
    world.change(8, |pr| {
        pr.comments = (0..250)
            .map(|i| Note("qsmits", format!("c{i}"), None))
            .collect();
        pr.comments.push(review(8, 0, "late-page"));
    });
    for round in 0..3 {
        for args in LISTS {
            let old = before(&world, args);
            assert_eq!(
                run(&world, &dir.path, args).0.unwrap(),
                old,
                "{round} {args:?}"
            );
        }
        later(&world, 100);
    }
}

#[test]
fn only_a_pr_that_changed_is_read_again() {
    let (world, dir) = (World::new(80), TempDir::new().unwrap());
    run(&world, &dir.path, &[]).0.unwrap();
    world.calls();
    let read_again = |what: &str, diff: usize| {
        later(&world, 3600);
        let old = before(&world, &[]);
        assert_eq!(run(&world, &dir.path, &[]).0.unwrap(), old, "{what}");
        let calls = world.calls();
        let talk: Vec<&String> = calls.iter().filter(|c| c.contains("message")).collect();
        assert_eq!(talk.len(), 1, "{what}: {talk:#?}");
        assert_eq!(talk[0].matches(":pullRequest(").count(), 1, "{what}");
        assert_eq!(diffs(&calls), diff, "{what}");
    };
    world.change(16, |pr| {
        pr.reviews.push(review(16, 0, "r2"));
        pr.updated = NOW + 60;
    });
    read_again("a new review", 0);
    // An edit that does not move updatedAt.
    world.change(16, |pr| {
        pr.reviews[0] = Note("mkinney", "withdrawn".into(), Some(NOW + 90))
    });
    read_again("an edited review", 0);
    // #21 has a safety word in its diff: the path does not decide.
    world.change(21, |pr| {
        pr.head = head(21, 1);
        pr.updated = NOW + 9000;
    });
    read_again("a new head", 1);
}

#[test]
fn a_change_in_the_second_of_the_read_is_seen_a_minute_later() {
    let (world, dir) = (World::new(20), TempDir::new().unwrap());
    world.change(16, |pr| pr.updated = NOW);
    run(&world, &dir.path, &[]).0.unwrap();
    // The same `updatedAt`, one more review.
    world.change(16, |pr| pr.reviews[0] = review(16, 0, "other"));
    later(&world, 61);
    let old = before(&world, &[]);
    assert_eq!(run(&world, &dir.path, &[]).0.unwrap(), old);
}

/// Done means 3. The limit can run out at each request: the answer is then
/// the one line, and no request follows.
#[test]
fn a_rate_limit_at_any_request_gives_one_line_and_no_list() {
    for args in LISTS {
        let world = World::new(12);
        let whole = before(&world, args);
        let dir = TempDir::new().unwrap();
        let (_, all) = run(&world, &dir.path, args);
        world.calls();
        let mut stops = 0;
        for left in 0..all {
            let dir = TempDir::new().unwrap();
            world.left.store(left, Ordering::SeqCst);
            let (answer, _) = run(&world, &dir.path, args);
            world.left.store(usize::MAX, Ordering::SeqCst);
            // At most the reads that ran at the same time were started.
            assert!(world.calls().len() <= left + 8, "{args:?} {left}");
            match answer {
                Err(CoorError::Service(line)) => {
                    stops += 1;
                    assert!(line.contains("GraphQL points"), "{line}");
                    assert!(
                        line.contains("resets at 2026-12-24T12:11:40Z, in 12 min"),
                        "{line}"
                    );
                    assert!(!line.contains('\n') && line.len() < 300, "{line}");
                }
                // Only the check of the heads after the list was left.
                Ok(text) => assert!(text == whole && left + 1 == all, "{args:?} {left}"),
                Err(other) => panic!("{other}"),
            }
        }
        assert!(stops + 1 >= all, "{args:?}");
    }
}

#[test]
fn a_program_without_graphql_gets_the_calls_of_before() {
    let (world, dir) = (World::new(20), TempDir::new().unwrap());
    *lock(&world.refuse) = Some("query(");
    for args in LISTS {
        let old = before(&world, args);
        assert_eq!(run(&world, &dir.path, args).0.unwrap(), old, "{args:?}");
    }
}

/// GitHub answers the list but refuses the batches: after a small number of
/// them the run uses the reads of before.
#[test]
fn refused_batches_do_not_multiply_the_requests() {
    for args in &LISTS[..2] {
        let (world, dir) = (World::new(80), TempDir::new().unwrap());
        let (old, calls) = before_calls(&world, args);
        *lock(&world.refuse) = Some("{number author");
        let (answer, used) = run(&world, &dir.path, args);
        assert_eq!(answer.unwrap(), old, "{args:?}");
        let refused = world.calls();
        let refused = refused.iter().filter(|c| c.contains("{number author"));
        assert_eq!(refused.count(), 8, "{args:?}");
        // The list, the labels, the check of the heads and the refused ones.
        assert!(used <= calls + 12, "{args:?}: {used}, before {calls}");
    }
}

/// One PR that GitHub cannot answer does not end the batches of the others.
#[test]
fn one_pr_that_fails_does_not_stop_the_batches() {
    for (bad, path) in [
        ("n1:pullRequest(number:1){number author", "/1/"),
        ("n16:pullRequest(number:16){number author", "/16/"),
    ] {
        let (world, dir) = (World::new(80), TempDir::new().unwrap());
        let args = LISTS[1];
        let (old, before) = before_calls(&world, args);
        *lock(&world.refuse) = Some(bad);
        let (answer, used) = run(&world, &dir.path, args);
        assert_eq!(answer.unwrap(), old, "{bad}");
        let calls = world.calls();
        let refused = calls.iter().filter(|c| c.contains(bad)).count();
        assert!((1..=6).contains(&refused), "{bad}: {refused}");
        // Only the reads of this PR are single ones.
        let single = |c: &&String| c.contains("/comments") || c.contains("/reviews");
        for call in calls.iter().filter(single) {
            assert!(call.contains(path), "{bad}: {call}");
        }
        // How many batches have the smaller size depends on the threads.
        assert!(used < before / 2, "{bad}: {used}, before {before}");
    }
}

/// A push between the list and the diff gives the diff of the new head: it
/// is not kept for the old one. A head that is gone is no error.
#[test]
fn a_diff_of_a_different_head_is_not_kept() {
    let (world, dir) = (World::new(9), TempDir::new().unwrap());
    *lock(&world.hook) = Some(Box::new(|world, call| {
        if call.contains(".diff ") {
            world.change(1, |pr| pr.head = head(1, 7));
            lock(&world.prs).retain(|pr| pr.number != 2);
        }
    }));
    run(&world, &dir.path, &[]).0.unwrap();
    *lock(&world.hook) = None;
    world.calls();
    world.change(1, |pr| pr.head = head(1, 0));
    later(&world, 100);
    run(&world, &dir.path, &[]).0.unwrap();
    let calls = world.calls();
    assert_eq!(diffs(&calls), 1, "{calls:#?}");
    assert!(calls.iter().any(|c| c.ends_with("pulls/1")), "{calls:#?}");
}

#[test]
fn many_agents_at_once_and_broken_files_give_the_same_list() {
    let (world, dir) = (World::new(40), TempDir::new().unwrap());
    let old = before(&world, &[]);
    let agents = || {
        std::thread::scope(|scope| {
            let runs: Vec<_> = (0..6)
                .map(|_| scope.spawn(|| run(&world, &dir.path, &[]).0.unwrap()))
                .collect();
            for each in runs {
                assert_eq!(each.join().unwrap(), old);
            }
        });
    };
    agents();
    let folder = dir.path.join("digest").join(name_of("scope"));
    let files = || {
        std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().path())
    };
    assert!(files().count() > 30);
    assert!(!files().any(|f| f.to_string_lossy().contains("tmp-")));
    for (i, file) in files().enumerate() {
        let text = std::fs::read(&file).unwrap();
        let broken = [&text[..text.len() / 2], b"", b"\xff\xfe"][i % 3].to_vec();
        std::fs::write(&file, broken).unwrap();
    }
    agents();
}

/// Done means 2: the chosen PR is read live, and when it changed, the next
/// list is live too.
#[test]
fn the_check_before_a_take_reads_the_pr_at_github() {
    let (world, dir) = (World::new(10), TempDir::new().unwrap());
    run(&world, &dir.path, &[]).0.unwrap();
    world.calls();
    let raw = |args: &[String]| world.raw(args);
    let clock = || world.now();
    let open = |_: &str| store(&dir.path);
    let session = Session::new(&raw, &clock, &open);
    let gh = |args: &[String]| session.call(args);
    let list = || list_open_prs(REPO, &gh, &mut Vec::new()).unwrap();
    let pr = list().into_iter().find(|pr| pr.number == 3).unwrap();
    assert_eq!(world.calls().len(), 0, "the list is from the cache");
    assert!(unchanged(REPO, &pr, &gh).unwrap());
    assert_eq!(world.calls().len(), 1);
    world.change(3, |pr| pr.labels = vec!["needs-rework"]);
    assert!(!unchanged(REPO, &pr, &gh).unwrap());
    let pr = list().into_iter().find(|pr| pr.number == 3).unwrap();
    assert_eq!(pr.labels, ["needs-rework"]);
    assert!(unchanged(REPO, &pr, &gh).unwrap());
    lock(&world.prs).retain(|pr| pr.number != 3);
    assert!(!unchanged(REPO, &pr, &gh).unwrap(), "not there any more");
    world.left.store(0, Ordering::SeqCst);
    assert!(unchanged(REPO, &pr, &gh).is_err(), "not checked is no yes");
}

#[test]
fn the_scope_keeps_hosts_programs_and_repositories_apart() {
    let name = scope(None, "gh", "A/b");
    assert_eq!(name, scope(Some("github.com"), "gh", "a/B"));
    for other in [
        scope(Some("ghe.example"), "gh", "a/b"),
        scope(None, "x", "a/b"),
        scope(None, "gh", "a/c"),
    ] {
        assert_ne!(name, other);
    }
    assert_eq!(
        repo_of(&["api", "repos/a/b/pulls/1"]).as_deref(),
        Some("a/b")
    );
    assert_eq!(
        repo_of(&["pr", "diff", "1", "--repo", "a/b"]).as_deref(),
        Some("a/b")
    );
    assert_eq!(repo_of(&["api", "user"]), None);
}
