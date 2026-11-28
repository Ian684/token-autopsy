# Name check (2026-11-28, web search, not a legal trademark search)

**Decision (2026-11-28, by the user): the project is named `token-autopsy`** (repository github.com/Ian684/token-autopsy). The working name `agentdoctor` was dropped because hyphenated look-alikes (`agent-doctor`, `agents-doctor`) exist in the same space. Web searches for `tokenautopsy` and `token-autopsy` found no project or package in this space (only unrelated crypto-token and auth-token forensics). The table below is the original check of the working name.


| Where | Exact `agentdoctor` | Similar names found |
|---|---|---|
| GitHub | no repository found with that exact name | `EXboys/agent-doctor` (diagnose/back up/repair local agent runtimes incl. Claude Code, Codex); `satoissei/agents-doctor` (AGENTS.md linter) |
| crates.io | not found | `agent-shield` has a `doctor` module (different name) |
| npm | not found | `agent-doctor` (rule-file auditor), `agents-doctor` |
| PyPI | not found | `agents-doctor`, `agent-doctor` (agent SDK) |

Conclusion: the exact name looks free on the three registries, but hyphenated look-alikes exist in the same space (AI coding agents), so confusion is possible. A trademark search was not done. The name is one constant (`APP` in crates/cli), so it can still change before release.

Sources: github.com/EXboys/agent-doctor, pypi.org/project/agents-doctor, pkgstats.com/pkg:agent-doctor, docs.rs/agent-shield.

## Registries and trademarks for `token-autopsy` (2026-11-29)

Not legal advice. Web searches and public registry APIs only.

| Check | Result |
|---|---|
| crates.io `token-autopsy`, `-air`, `-sdk`, `-server` | free (API returns 404) |
| npm `token-autopsy`, PyPI `token-autopsy` | free (404) |
| Web search for the trademark "token autopsy" / "TokenAutopsy" | no filing or product found; closest hits are unrelated (TOKENAUTIC, several TOKEN marks, an abandoned AUTOPSY CLINIC) |
| **Autopsy®** (Basis Technology / Sleuth Kit Labs) | a registered mark for open-source **digital forensics software**, the same broad class (software). |

Assessment:
- "token-autopsy" is a two-word descriptive phrase in a different field (AI-agent token profiling, not disk forensics), and it is never styled to look like the Autopsy logo. The risk of confusion looks low, but it is not zero, because both are developer-facing software.
- To lower it: never call the tool "Autopsy" alone, keep the hyphenated lower-case name, and don't use Autopsy's logo or colours.
- Search indexes of trademark databases are incomplete. Before any commercial use or a formal registration, search the registers directly:
  - TIPO, Taiwan: https://twtmsearch.tipo.gov.tw (classes 9 and 42);
  - USPTO: https://tmsearch.uspto.gov;
  - EUIPO / WIPO: https://branddb.wipo.int.

  Those search pages are interactive, so this check was not run here.

Sources: trademarks.justia.com (TOKENAUTIC 97906197, AUTOPSY 85887826, AUTOPSY CLINIC 90070158), autopsy.com, en.wikipedia.org/wiki/Autopsy_(software).
