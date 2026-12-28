# Handoff: plain-words

The cleanup round after 0.5.0: one plain word per thing (the audit's group J), then the audit's
findings from the top (`docs/handoff/ui-audit.md`). Branch `simpler-setup`.

## Where things stand

**Done:** the glossary (README, "Words Ferry uses"); the list of retired words
(`scripts/words/retired.tsv`) and its check (`make words-check`).

**In progress:** Part 1, terminology: the app's strings, Help pages, guides, the CLI's text.

**Not started:** Part 2, the audit's findings.

## The glossary, and what was decided on the points the audit left open

README.md, "Words Ferry uses", is the glossary. Decisions:

- American spelling.
- **Remove** takes a location, connection, vault or sync out of Ferry and touches no file;
  **Delete** destroys a file.
- **Help**, not Handbook, in everything a person reads. Code identifiers (`HandbookTopic`, the
  `handbook-*.md` file names) stay.
- A sync joins **folders**: "the first folder" and "the other folder" (or "the other folders")
  only where direction matters (Mirror, Add Only). "Side", "place", "hub" and "target" are not
  shown.
- A run that waits for the person: state **Needs approval**; buttons **Review**, **Approve**,
  **Don't Run**.
- What a run would do: **changes**; **Preview Changes**, **Review Changes**.
- Conflict buttons: **Keep Both**, **Keep the Version in ‹folder›**. The rule for a sync:
  "Keep both", "Keep the newer version", "Keep the first folder's version", "Keep the other
  folder's version".
- CLI: help text and output use the glossary; command and flag names are unchanged.

## How to check

```sh
make words-check     # fails on a retired word in the catalogues, Help pages, README, guides
```

## The audit, finding by finding

(Filled in as the work goes: already fixed / fixed here (commit) / left (why).)
