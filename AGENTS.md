# Repository Instructions

## Design principles

Gua is a language-independent runtime automation protocol for games. Read
[README.md](README.md) and the [protocol](protocol/specs/protocol.md) before
product or architecture changes.

- [Specifications](protocol/specs) and [schemas](protocol/schema) define the
  cross-language contract. Update them and affected clients together when
  behavior changes. Preserve the monorepo unless explicitly asked to split it.
- Keep semantic UI distinct from explicitly registered, read-only World Objects
  and separately authorized game input. Observation, actions, virtual time,
  recording and visual testing share the protocol boundary.
- Keep `native/gua-core` the reference implementation with a stable C ABI.
  Layer thin C++ wrappers and ImGui integration over it. Use P/Invoke for .NET,
  polling or event queues across language boundaries, and C++ and C# as the
  primary test APIs. Inspector, MCP and WebMCP consume runtime state. Keep
  TypeScript out of runtime ownership.
- Godot 4.7 and Unity 6 adapters reflect standard host UI automatically on
  each snapshot and dispatch through normal host controls. Preserve this
  responsibility in ImGui and new adapters. Game code need not redeclare
  observable controls. Keep engine details in adapters and avoid expanding
  into an engine, editor automation, image recognition QA or a UI framework.
- Use MSVC as the primary Windows toolchain. Keep shared native code portable
  to Apple Clang and Android NDK Clang with standard C++20 and isolated
  platform code. Keep generated output, dependencies and local builds out of git.

## Contract Validation

- Use issue acceptance conditions as the validation baseline, not expectations
  derived only from the implementation. Resolve ambiguous contracts against the
  existing specs, compatibility, and responsibilities before validating.
- In the PR, briefly map each major condition: required behavior -> concrete
  contract violation -> test location and assertion -> execution evidence and
  unverified scope. Reuse existing tests; do not add duplicates to raise counts.
- Select negative cases by change risk: boundaries, missing/duplicate results,
  correlation mismatch, partial failure, expiry/cancellation, disconnect/reset,
  authorization loss, or storage failure. Do not require unrelated cases.
- For a few high-impact contracts, confirm the test detects a violation using
  the pre-fix implementation, an invalid response, fault injection, or a local
  deliberate mutation. Verify that the fault fires and the intended assertion
  fails; an unrelated environment error is not detection evidence. Keep deliberate
  mutations in a disposable checkout or equivalent and out of submitted changes.
- Check contract-required counts, correlation IDs, and completion states before
  checking every array item; an empty array must not pass a required-result check.
  For failures, assert the required error, processing stage, and side effects,
  rather than merely that an exception occurred.
- Keep evidence specific to the implementation and client/transport path tested.
  Distinguish schema/Fake/unit checks, real transport, real engine, and packaged
  consumer checks; another implementation's negative tests cannot prove this path.
- Record the tested commit, environment, command, result, and relevant log or
  artifact references. Distinguish old-commit success, skips, unrun checks, and
  success only on rerun from consistent validation of the final commit.
- State unverified scope and reasons against existing acceptance conditions;
  disclosure does not waive required conditions. Low-impact documentation changes
  need content/consistency checks, not invented runtime tests. Do not require full
  mutation testing, a new test framework, every case on every PR, or revalidation
  of all past PRs as a prerequisite.

## Review and automatic audit gate

Use the merge base with the intended target branch. Review **all** branch
commits since that point, staged and unstaged changes, and relevant untracked
files. Judge the combined behavior and affected boundaries, even when the
latest commit only changes documentation. Apply the highest applicable risk.

| Independent audit | Cumulative scope |
| --- | --- |
| Required | Pre-release cumulative review, or changes to protocol semantics, ABI, permissions, remote communication, concurrency or lifecycle. Include normative wording and weakened checks that protect these contracts, regardless of file extension. |
| Recommended | Ordinary features and fixes, including adapter changes outside the required categories. |
| Normally skip | Typos, translations and similarly low-risk edits that preserve meaning and verification strength. |

Run focused validation first. For independent investigations use
[$gua-bug-hunt](.codex/skills/gua-bug-hunt/SKILL.md). When an audit applies:

1. Before handoff spawn one [gua_auditor](.codex/agents/gua-auditor.toml).
   Explicitly prohibit edits even if session permissions override the sandbox.
   Supply task scope, base, `git status --short`, cumulative committed diff,
   `git diff --cached`, `git diff`, relevant untracked contents, contract mapping
   and accessible evidence or artifact references.
2. Wait for the report. The parent independently validates and deduplicates
   findings. Discard unsupported, speculative, style-only or unrelated claims.
   Only the parent applies confirmed in-scope fixes when implementation was
   authorized. Rerun focused checks and allow at most one final cumulative
   pass after audit fixes (two total). Stop on a clean report.
3. Do not nest automatic audits inside a read-only audit or the fix phase of
   `scripts/run-local-pr-audit.ps1`. Honor explicit user opt-outs. With no
   cumulative changes there is nothing to audit.

For an explicit [PR-wide audit](docs/bug-hunting-subagent.md), run
`scripts/run-local-pr-audit.ps1 -Base origin/main`. The harness owns the loop.
Use `-Fix` for authorized repairs and focused checks, up to four passes.
