//! Tests of the trigger check of the workflow files (NeoTech/agent-swarm#304): each form of `runs-on`, of a matrix and of `on`.

use super::workflows::check;

fn run(text: &str) -> Result<(), String> {
    check(
        text,
        &["pr-test".into(), "cut".into()],
        &["workflow_dispatch".into(), "push".into()],
    )
}

fn file(on: &str, runs_on: &str) -> String {
    format!("name: x\n{on}\njobs:\n  a:\n    {runs_on}\n    steps:\n      - run: echo hi\n")
}

#[test]
fn a_hosted_job_can_have_each_event() {
    for runs_on in [
        "runs-on: ubuntu-latest",
        "runs-on: ubuntu-latest # not self-hosted",
        "runs-on: [ubuntu-latest]",
        "runs-on:\n      - macos-15",
        "strategy:\n      matrix:\n        os: [ubuntu-latest, macos-15]\n        arch: [x64, arm64]\n    runs-on: ${{ matrix.os }}",
        "strategy:\n      matrix:\n        os:\n          - ubuntu-latest\n    runs-on: ${{ matrix.os }}",
        "strategy:\n      matrix:\n        include:\n          - {os: ubuntu-latest, arch: x64}\n          - os: windows-2025\n    runs-on: ${{ matrix.os }}",
        "strategy: {matrix: {os: [ubuntu-latest], arch: [x64]}}\n    runs-on: ${{ matrix.os }}",
        "uses: ./.github/workflows/b.yml",
        // The key outside the matrix is not a value of it.
        "strategy:\n      matrix:\n        os: [ubuntu-latest]\n    runs-on: ${{ matrix.os }}\n    env:\n      OS: ${{ matrix.os }}",
        "strategy:\n      matrix:\n        include:\n          - {arch: x64,\n             os: ubuntu-latest}\n    runs-on: ${{ matrix.os }}",
    ] {
        assert_eq!(run(&file("on: pull_request", runs_on)), Ok(()), "{runs_on}");
    }
}

#[test]
fn a_job_for_our_labels_has_only_the_permitted_events() {
    for runs_on in [
        "runs-on: pr-test",
        "runs-on: 'PR-Test'",
        "\"runs-on\": pr-test",
        "runs-on: [self-hosted, big]",
        "runs-on: [self-hosted,\n      pr-test]",
        "runs-on: [linux, x64]",
        "runs-on:\n      - self-hosted\n      - other",
        "runs-on:\n    - cut",
        "runs-on:\n      group: big",
        "runs-on:\n      labels: [cut]",
        "runs-on:\n      labels:\n        - cut",
        "runs-on: ${{ inputs.runner }}",
        "runs-on: ${{ github.repository == 'a/b' && 'pr-test' || 'ubuntu-latest' }}",
        "runs-on: ${{ matrix.os }}\n    strategy: {matrix: {os: [cut]}}",
        "runs-on: ${{ matrix.os }}\n    strategy: {matrix: ${{ fromJSON(x) }}}",
        // The values of the matrix: an expression, a default label, a key that is not there.
        "runs-on: ${{ matrix.os }}",
        "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        os: ['${{ vars.RUNNER }}']",
        "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        os:\n          - ${{ vars.RUNNER }}",
        "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        os: [linux]",
        "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        include:\n          - os: linux",
        "runs-on: ${{ matrix.os }}\n    strategy: {matrix: {os: [ubuntu-latest, linux]}}",
        "runs-on: ${{ matrix.os }}\n    strategy: {matrix: {os: ${{ vars.RUNNERS }}}}",
        "runs-on: ${{ matrix.cfg.os }}\n    strategy: {matrix: {cfg: [{\"os\": linux}]}}",
        // Each value counts, not only the first one of a line; and each form of a list.
        "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        include: [{os: ubuntu-latest}, {os: \"${{ vars.RUNNER }}\"}]",
        "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        include: [{os: ubuntu-latest}, {os: linux}]",
        "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        os: [[linux, x64], [ubuntu-latest]]",
        "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        os:\n          - - linux\n            - x64",
        "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        include:\n          - os: ubuntu-latest\n          -   os: linux",
        "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        include:\n          - {arch: a,\n             os: linux}",
        "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        os: [ubuntu-latest]\n        include: ${{ vars.MORE }}",
        "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix: *common",
        "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        include:\n          - os: ubuntu-latest\n          - &a os: linux",
        "runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        os: [ubuntu-latest]\n        include: *more",
        "runs-on: *runner",
        "runs-on: >-\n      pr-test",
        "uses: example/other/.github/workflows/b.yml@v1",
    ] {
        assert!(
            run(&file("on: pull_request", runs_on)).is_err(),
            "{runs_on}"
        );
        assert_eq!(
            run(&file("on: workflow_dispatch", runs_on)),
            Ok(()),
            "{runs_on}"
        );
    }
    assert!(run("on: pull_request\njobs: {a: {runs-on: cut}}\n").is_err());
}

#[test]
fn each_form_of_on_is_read_or_refused() {
    for good in [
        "on: push",
        "on: [push, workflow_dispatch]",
        "\"on\": push",
        "on:\n  push:\n    branches: [main]\n  workflow_dispatch:",
        "on:\n  - push\n  - workflow_dispatch",
        "on:\n- push",
        "on: # events\n  push: {}",
    ] {
        assert_eq!(run(&file(good, "runs-on: cut")), Ok(()), "{good}");
    }
    for bad in [
        "on: pull_request_target",
        "on: [push, pull_request]",
        "on:\n  push:\n  issue_comment:",
        "on:\n  push:\n    branches: [main]\n  pull_request:\n    branches: [main]",
        "on:\n  - push\n  - workflow_run",
        "on: {push: , pull_request: }",
        "on: *events",
        "on: [push,\n  pull_request]",
        "on: push\non: pull_request",
        "on:",
        "name: y",
    ] {
        assert!(run(&file(bad, "runs-on: cut")).is_err(), "{bad}");
    }
}
