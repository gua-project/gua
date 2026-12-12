---
name: gua-bug-hunt
description: Find and evidence bugs, regressions, race conditions, protocol drift, and missing failure handling in the Gua repository. Use when Codex is asked to audit a change, investigate suspicious behavior, perform a bug sweep, or delegate an independent read-only bug-finding pass to a subagent.
---

# Gua Bug Hunt

Act as an independent defect investigator. Prefer a small number of reproducible,
high-confidence findings over a long list of speculative concerns.

## Establish the contract

1. Read [AGENTS.md](../../../AGENTS.md), [README.md](../../../README.md) and
   the [protocol](../../../protocol/specs/protocol.md).
2. Inspect the requested component or reconstruct the cumulative review scope
   defined in AGENTS.md. Include nearby tests and applicable schemas.
3. Select every affected lane in the [audit matrix](references/audit-matrix.md),
   including indirect consumers. Skip unrelated lanes.
4. Check the Contract Validation mapping against the supplied context, PR body
   or explicitly referenced artifacts. Could a broken implementation pass?
   Verify selected violation-detection evidence on the actual path. Mark missing
   or inaccessible evidence unverified within this pass.

## Investigate

1. Trace data and ownership across the complete affected path. For example,
   follow an action from schema to C ABI, adapter, bridge, MCP or testing client,
   and observed result.
2. Form a concrete failure hypothesis with required preconditions and expected
   observable impact.
3. Search existing tests before creating a reproducer. Use the repository's
   narrowest available test or smoke command.
4. Reproduce the failure when safe. Keep diagnostics and temporary artifacts
   outside tracked source, and remove them after use.
5. Check whether concurrent access, reset/session boundaries, stale snapshots,
   sensitive values, and partial host support change the result.
6. Discard a concern if source and bounded verification do not support it.

## Respect the investigator boundary

- Default to read-only diagnosis. Do not edit product code unless the user also
  asks for a fix.
- Do not report style preferences, broad redesign ideas, or missing features as
  bugs unless they violate an explicit contract.
- Do not weaken assertions merely to make a failing test pass.
- Preserve user changes and ignore unrelated dirty-worktree files.

## Report findings

Order findings by severity. For each confirmed issue include:

- severity and concise title;
- exact file and tight line range;
- trigger or reproduction steps;
- expected versus actual behavior;
- why the contract proves it is a defect;
- the narrowest sensible fix direction;
- verification performed and any remaining uncertainty.

Say explicitly when no actionable bug is found. In that case, list the audited
surfaces and verification commands, then note only concrete residual risks.
