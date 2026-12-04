---
name: challenge-tdd-review
description: Challenge proposed work against existing code and documentation, implement testable changes with TDD, and close code and security review with one persistent reviewer agent. Use for implementation and change requests; for questions or planning, apply only the relevant challenge and evidence checks.
---

# Challenge, implement, and review

The primary agent owns the task from initial assessment through fixes and final verification on merged PR. Reuse created branch and worktree for you if you found you are running in one. One reviewer agent returns feedback to the same implementer. Finish only when the requested outcome and applicable verification and review gates are satisfied.

## Challenge before changing

- Understand what user wants, clarify unclear sub-optimal or contradicting points. Inspect applicable repository instructions, relevant implementation, tests, and documentation before choosing an approach.

## Implement with TDD

- Keep application behavior and acceptance tests, protocol clients, domain fixtures, and database fixtures in the implementation language (Rust for Justobox). Keep Python tests for Python automation. A deployment YAML script may start tools, but must not become a parallel application test framework. Preserve coverage when migrating existing tests.

- Identify a minimal set of acceptance cases covering the changed behavior and material gaps, including relevant errors and boundary conditions. Follow existing public interfaces and test conventions.
- For each behavior, write the smallest failing test at the relevant public boundary. Run it before implementation and record the command and expected behavioral failure. A broken test harness or missing dependency is not the required red result; repair the harness or report the verification blocker honestly.
- Implement enough to pass, rerun the affected tests, then simplify while green. Name tests by the user-visible condition and expected result; keep transport, setup, and cleanup in reusable fixtures. Do not add assertions that merely duplicate implementation details.
- Format test bodies in Arrange, Act, Assert (AAA) order. Put a blank line between phases and omit comments that label the phases.
- Prefer a `deleted_at` tombstone for user-visible records with a deletion lifecycle. Make dependent cleanup explicit in the Rust purge workflow so retention expiry, erasure requests, and user actions can be audited. Use `ON DELETE CASCADE` only for dependent data with no independent lifecycle when the purge workflow can account for its removal. Document the reason beside each exception.
- Follow repository complexity, lint, licensing, and isolation requirements. Use isolated Compose projects and disposable volumes when applicable; do not test against live user data. Run the required affected checks, including all-target Clippy with warnings denied for Rust when the repository requires it, and configured complexity checks for Python automation and tests.

## Use one persistent reviewer agent

After implementation and relevant checks pass, start exactly one reviewer agent for the task. That same agent owns code, security, and simplicity review and every subsequent re-review through completion. Keep its agent identifier and resume or send follow-up work to it; do not create separate reviewers by specialty or start new agents for review iterations. Use available agent tools under the environment's delegation rules; do not select another provider or model without authorization. Prefer a tool that supports follow-up with the same agent. The primary implementer retains ownership of edits and final verification.

Give the reviewer the user's outcome, acceptance criteria, applicable instructions, changed file paths and diff (including new or untracked artifacts), relevant existing code/docs, and verification evidence. Ask it to inspect independently rather than endorse the implementer's conclusions. Use a read-only reviewer and a stable change snapshot. It must return findings to the primary implementer and must not spawn agents or edit shared files.

The same reviewer covers both areas:

- **Architecture** How good and maintainable overall.
- **Code and simplicity:** Check correctness, regressions, acceptance coverage, compatibility with code and docs, complexity, maintainability, and simplicity. Look for unused abstractions, duplicated state, and unnecessary services. For instruction-only changes, exercise realistic scenarios and check routing, scope, and completion behavior.
- **Security:** Check changed trust boundaries, authorization and tenant isolation, untrusted input, credentials and logging, resource limits, dependency/license changes where applicable, and failure recovery. For skills and automation instructions, also check scope expansion, permission bypass, prompt injection, unsafe actions, and claims of verification without evidence.

Require findings with severity, exact location, concrete failure or attack scenario, and recommended correction or regression coverage. Ask for an explicit no-findings result when appropriate, plus checks performed and remaining limitations for both areas. 

## Close the feedback loop

- Triage every finding against the task and evidence. Fix valid findings; explain rejected findings with evidence. Raise unresolved product decisions with the user instead of discarding them.
- For a behavioral defect, first reproduce it with a failing regression test when applicable, then fix it and rerun affected checks. Use scenario/content validation for instruction-only corrections.
- After fixes, send the updated snapshot, related changes, verification evidence, and finding dispositions back to the same reviewer agent. It owns every review iteration and checks fixes plus their effects on code, security, and simplicity. Do not spawn a new agent for re-review. If environment rules prevent reuse, report the review blocker instead of creating more agents.
- Stop iterating when the final changes have no unresolved actionable findings and applicable checks pass. If a genuine blocker, unavailable capability, or unresolved user decision prevents that, report the outstanding work and do not label the task complete. Do not expand scope or retry indefinitely to manufacture a green result.

## Open the pull request and verify CI

- Once local verification and review pass, commit only the task's changes to its branch without pausing for diff approval. Push the branch and open a GitHub pull request against the intended base. Reuse an existing pull request for the branch.
- Monitor the build and required CI checks for the latest pull request commit. Investigate failures, verify and review fixes, push them, and check the new commit. If checks cannot run or their results are unavailable, report the blocker and the pull request link.
- Once the build and required checks pass, share the pull request link and summarize the verification and review results. Merge only with explicit authorization.
