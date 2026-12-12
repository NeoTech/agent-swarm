# Merge train demo

This is stage 3 of `docs/decisions/349-merge-train.md` (#349). The demo
shows that a train of three PRs lands on one gate run. Then it shows that
a red PR leaves the queue through the split, and that the good PRs land.

The demo uses:

- a throwaway public repository on GitHub (its name starts with
  `coor-train-demo` or `coor-bisect-demo`), with GitHub-hosted runners;
- a local broker: the Worker in Miniflare on your computer, with the local
  test identities (no Cloudflare account);
- the `coor` CLI, git and the GitHub CLI.

## Offline run (no network)

The same scenario runs with a local bare git repository as the origin and a
stand-in for the GitHub CLI. It is part of `npm test`.

```sh
cargo build -p coor
cd worker && npm ci && npm run test:train-demo
```

## Run on GitHub

1. Make an empty public repository, for example
   `<owner>/coor-train-demo`. Do not add a README: the demo pushes the
   first commit (`gate.sh`, `src/base.txt` and
   `.github/workflows/coor-train-gate.yml`, a copy of
   `demo/merge-train/gate.yml`).
2. Log in with the GitHub CLI with access to that repository (contents,
   pull requests and actions write), and let git use it:
   `gh auth setup-git`.
3. Run the demo from this repository:

   ```sh
   cargo build -p coor
   cd worker && npm ci
   npm run demo:train -- --repo <owner>/coor-train-demo --out ../train-demo-report.json
   ```

   Or run the `integration` test:
   `COOR_TRAIN_DEMO_REPO=<owner>/coor-train-demo node --test test/train_demo_live.test.mjs`.

The run takes about 10 to 20 minutes: five gate runs on GitHub-hosted
runners. A public repository uses no billed minutes.

## What the report shows

The report is JSON. For each phase it has the PRs, and for each train the
gate runs (candidate, PRs, run id, URL, result), the landed PRs, the tree
check of each landing set (`tree_match`) and the end state.

- Phase `green`: one train with three members, one gate run, three landed
  PRs, `tree_match: [true]`, end `landed`.
- Phase `red`: four gate runs. The full set is red, the first two are red,
  the first one is green: the broker names the red PR. The first PR lands.
  The last PR lands in a new train of one. The red PR is not on `main`;
  the demo closes it.

## Notes

- The demo refuses a repository whose name does not start with
  `coor-train-demo` or `coor-bisect-demo` (the throwaway repository of the
  red main bisect demo, #367; the owner allowed the train run on it, #349).
  A repository that has a base branch must already have
  `.github/workflows/coor-train-gate.yml` and a `gate.sh` that is red when
  a file under `src/` has the line `RED`.
- The gate workflow has two report steps for a broker that GitHub can
  reach (variable `COOR_URL`, secret `COOR_CI_TOKEN`). The demo does not
  set them: the merger reads each run at GitHub and reports it (record
  section 17, decision 2).
- A second run on the same repository is possible: each run uses new
  branch names.
