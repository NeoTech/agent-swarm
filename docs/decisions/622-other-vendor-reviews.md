# 622: reviews by another vendor than the writer

A repository can want its reviews from another vendor than the writer.
`coor digest --help-wanted` gets two keys of the rules file and the option
`--vendor`.

1. **The vendor is a known word, not each word after the `·`.** Real lines
   have an account after the `·` (`Agent: egg-mk · mkinney`), a vendor
   (`Agent: rock-jay · Claude`), a vendor and a remark (`· Codex,
   independent ...`, `· Claude (claude-opus-5-6).`) or no `·` and a vendor
   in parentheses (`Agent: m5 triage job (Claude), independent`). The rule:
   the first word after the first `·` when it is a known vendor word, else
   the first word in parentheses that is one. A word ends at the first
   character that is not an ASCII letter or digit, and the case does not
   matter. The list has aliases of the same vendor (`anthropic` is Claude;
   `openai`, `gpt` and `chatgpt` are Codex; `google` is Gemini; `xai` is
   Grok), so two names of one vendor are the same vendor. Dropped: each
   first word after the `·` as the vendor (an account would be a vendor,
   and two accounts would be two vendors); a vendor word in the id
   (`review-job-codex`), which is a name, not a statement. A new vendor
   needs a new word in the list.
2. **The caller names its vendor with `--vendor <name>`.** coor knows no
   vendor of the caller today: the settings, the broker identity and the
   agent id do not have one. The option takes one known word only, so a
   typing error is a usage error, not an unknown vendor. Dropped: a key in
   `config.toml` (a second place to keep true for a session that changes
   its model), and reading the vendor from the agent id.
3. **Safest reading of an unknown vendor.** With `other_vendor_reviews`, a
   review counts only when both vendors are known and differ. An unknown
   reviewer vendor does not count, also after the wait. An unknown writer
   vendor means that no review counts; the reason of the entry says so.
   `--take` without `--vendor` gives no `review` entry while the key is on,
   with a note: the review of an unknown caller would not count. The list
   without `--take` is filtered only when `--vendor` is given, so a person
   who reads the list still sees each PR.
4. **The wait starts at the head, and fails closed.** The clock of
   `other_vendor_wait_hours` starts at the newer of the opening and the
   last commit of the PR: a new head starts a new wait. The PR list has no
   commit time (#592), so one read for each PR gets it, only when the wait
   key is set. When the read fails, the wait is not over. After the wait
   each review of the writer's vendor counts. Dropped: the literal reading
   "only while no review of another vendor exists", which with two needed
   reviews would never let the second one count; the last update of the PR
   (`updatedAt`), which each comment moves.
5. **Off by default, the built-in profile unchanged.** Both keys are unset
   in the built-in Camcraft profile, so its lists do not change. A wait
   key without `other_vendor_reviews = true` is a config error, not a key
   that does nothing. Only `review` entries are filtered: an audit and a
   takeover are not reviews.
6. **The note of a PR with no `Agent:` line** is given with each rules: a
   review from the account of the author is read as the author's own
   (`collect_reviews`), so it does not count; a review from a different
   account does. It is a note, not a change of the list.
7. **The `--take` answer** has `author_agent` and `author_vendor` (`null`
   when not known). The `--json` list does not get a new field: it has
   `author_agent` already, and the list of the built-in profile stays the
   same.
8. **A record that does not count goes before the reviews are counted.**
   One review of each agent counts, so a record without a vendor would hide
   the corrected record of the same agent. The records are removed first,
   as #604 does for a failed audit. The test "the caller reviewed this
   head" reads the records before the removal: else a loop of `--take`
   gives the same agent the same PR each time. The agent gets a note that
   asks for a corrected record.
