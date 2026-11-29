# 23: the rolling version (the part with no maintainer decision)

Issue: #23, the comment "a rolling version from the first deploy". This
work came with PR #41 (#4). The agent took each choice below alone. The
maintainer can overrule each entry. The other parts of #23 (the release
workflow, the `subscribed` frame, `coor doctor`, the probe) are not in this
work.

## 23.1 The version text

- **Status**: proposed.
- **Chosen**: one version text for the CLI and the Worker:
  `<base>-dev.<N>+<commit>`, for example `0.1.0-dev.41+0a1b2c3`.
  - `<base>` is the version of the manifests (`cli/Cargo.toml` and
    `worker/package.json`). The two manifests now say `0.1.0` (they said
    `0.0.0`). A test fails if they differ.
  - `<N>` is the number of commits after the last tag `v<number>...` that
    `HEAD` can reach, or of all commits of `HEAD` when there is no such tag.
  - `<commit>` is the first 7 characters of the commit ID.
  - A commit with the tag `v<base>` has the version `<base>` only.
  - A build with no git data (a source archive) has
    `<base>-dev.0+unknown`.
- **Why**: the text is a Semantic Versioning 2.0.0 text. The pre-release
  part `dev.<N>` gives the order, and the build part `+<commit>` names the
  commit and has no effect on the order.
- **Why `0.1.0`**: the comment on #23 gives this text. A change of the
  manifest version is not a release: no tag was made.
- **Known limits**: a shallow clone counts only the commits that it has.
  `<N>` counts the commits of the branch that was built, so two branches
  can have the same `<N>`; the commit text then shows the difference. A
  changed work tree is not marked.

## 23.2 One rule, two build steps

- **Status**: proposed.
- **Chosen**: `cli/build.rs` writes the text into the CLI
  (`coor::VERSION`, `coor::COMMIT`). `worker/scripts/version.mjs` writes it
  into the generated module `worker/src/version.ts` (not in git) and into
  `worker/dist/version.json`. The npm scripts `build`, `typecheck`, `test`
  and `postinstall` run it.
- **Chosen**: the two steps have the same rule, in two languages. Three
  checks keep them equal:
  - `worker/test/install_e2e.test.mjs` compares `coor --version` with
    `dist/version.json`.
  - `coor install` reads `version.json` of the build folder and refuses a
    version that is not equal to its own, unless `--force`. A folder with no
    `version.json` gets a stderr note.
  - `cli/tests/cli.rs` compares the base versions of the two manifests.
- **Why**: the CLI build must not need Node.js, and the Worker build must
  not need Rust. One shared program is not possible with that rule.
- **Dropped**: the Worker reads the version from the binding
  `COOR_VERSION`. The binding says what the installer recorded. The
  generated module says what the modules are. `/health` must show the
  second one.
- **Dropped**: a committed `version.ts`. Each build would change a tracked
  file.

## 23.3 Where the version shows

- **Status**: proposed.
- `coor --version` prints `coor <version> (protocol <n>)`.
- `GET /health` answers `ok`, `service`, `protocol`, `version`, `commit` and
  `deployed_at`. `version` and `commit` come from the generated module.
  `deployed_at` is the binding `COOR_DEPLOYED_AT`, which `coor install`
  sets from the UTC clock of the machine that installs. The Worker shows it
  only if it has the form `YYYY-MM-DDTHH:MM:SSZ`; if not, `deployed_at` is
  `null` (a local test run has no binding). The answer has no secret and no
  other binding.
- After a rollback, `deployed_at` is the install time of the version that
  came back.
- The `User-Agent` header stays `coor/<base>`: it does not show the commit.

## 23.4 The order of two versions

- **Status**: proposed.
- **Chosen**: `cli/src/install/version.rs` has the precedence rule of
  Semantic Versioning 2.0.0 (item 11): the three numbers; then a release is
  newer than each pre-release of the same numbers; then the pre-release
  identifiers from left to right (a number is lower than a text). The build
  part is not compared.
- So `0.1.0-dev.41` is newer than `0.1.0-dev.40`, and the release `0.1.0`
  is newer than each `0.1.0-dev.<N>`. `coor install` refuses an older
  version over a newer one, unless `--force`.
- No new dependency: the rule is about 40 lines.
