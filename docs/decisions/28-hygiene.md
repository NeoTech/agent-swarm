# Issue 28 decision record

Status is proposed - waits for the maintainer.

- Use the public health route and a channel-scoped identity route for
  `coor doctor`. This works with each agent role and checks the protocol
  before the CLI sends its token. Drop use of the admin token list because
  most agents cannot read it. Use exit codes 0, 1 and 2 to match other
  CLI checks.
- Keep the deletion procedure with the Cloudflare account operator. Use a
  private maintenance deployment to clear one object. Drop a public delete
  route because it could remove active data and reset the sequence.
- Review pins once a month and start fixes for security advisories when
  found. Block the gate on audit failures. Use exact transitive overrides
  for sharp, undici and KaTeX while the pinned tools require insecure
  versions. Drop tool downgrades and advisory exceptions. See
  [the update policy](../dependencies.md).
- Use one `AGENTS.md` block for Codex, Grok Build and Google Antigravity.
  Each supports that file. Use shell commands from the existing skill and
  preserve its Claude commands. Drop separate skill copies.
  [Codex](https://developers.openai.com/cookbook/examples/gpt-5/codex_prompting_guide),
  [Grok Build](https://docs.x.ai/build/features/skills-plugins-marketplaces),
  [Google Antigravity](https://antigravity.google/docs/ide-rules).
