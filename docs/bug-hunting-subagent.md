# Bug-hunting subagent

The repository includes the project-local Codex skill `$gua-bug-hunt` for an
independent, evidence-driven defect pass. See [AGENTS.md](../AGENTS.md) for
design principles, validation requirements and the risk-based audit gate.

Ask the main agent to delegate a bounded component or diff, for example:

```text
Use $gua-bug-hunt in a subagent to audit packages/mcp for reproducible protocol
and error-handling bugs. Keep the pass read-only and return file/line evidence,
reproduction steps, and verification results.
```

For automatic review, give one auditor the cumulative diff across all affected
boundaries. The [audit matrix](../.codex/skills/gua-bug-hunt/references/audit-matrix.md)
lists the checks for each boundary.

## Applying the audit gate

| Cumulative change | Decision | What to check |
| --- | --- | --- |
| Only a README typo | Normally skip | Check wording and links locally. No runtime lane applies. |
| Unity-only fix for a duplicated TMP label with unchanged contracts | Recommended | Unity 6 reflection and the existing label-count assertion in `UnityIntegrationTests.cs`. |
| Documentation follows an earlier C ABI struct change on the branch | Required | Core C ABI layout/version and affected consumers, including .NET P/Invoke and C++ helpers where they use that struct. |

## Pull-request-wide local audit

For an explicit PR-wide review, run the harness from the PR branch or worktree:

```powershell
git fetch origin main
./scripts/run-local-pr-audit.ps1 -Base origin/main
```

This runs one dedicated cumulative `codex review` plus three independent,
read-only Gua boundary reviews covering protocol/core, engine adapters, and
protocol consumers. If the worktree is dirty, the dedicated reviewer also runs
the uncommitted-change preset so staged, unstaged, and untracked fixes are not
lost between passes. Reports are written under the system temporary directory
rather than the repository.

To validate findings, apply supported fixes, run focused verification, and
repeat the complete audit until no files change or four passes finish:

```powershell
./scripts/run-local-pr-audit.ps1 -Base origin/main -Fix
```

Use `-Sequential` if the host cannot sustain four concurrent Codex sessions.
The harness never commits, pushes, or posts review comments. Exact parity with
the GitHub Connector is not guaranteed because its private prompt and runtime
configuration are not available locally.
