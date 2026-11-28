---
name: challenge-tdd-review
description: Challenge proposed work against existing code and documentation, implement testable changes with TDD, and close code and security review with one persistent reviewer agent. Use for implementation and change requests; for questions or planning, apply only the relevant challenge and evidence checks.
---

# Challenge, implement, and review

The primary agent owns the task from initial assessment through fixes and final verification. One reviewer agent returns feedback to that same implementer. Finish only when the requested outcome and applicable verification and review gates are satisfied.

Setup worktree as `worktree-<root_folder_name>-YYYYMM-DD-<feature>/`.

## Challenge before changing

- Establish the user's intended outcome and observable acceptance conditions. Inspect applicable repository instructions, relevant implementation, tests, and documentation before choosing an approach.
- Check the idea for internal contradictions, conflicts with current behavior or documentation, unnecessary complexity, duplicated capabilities, and better existing extension points. Tie objections to evidence and explain their practical effect; do not invent objections to satisfy this step.
- Resolve routine implementation choices autonomously. When competing requirements or a consequential product tradeoff cannot be resolved from context, explain the conflict and ask a focused question through the available input mechanism. Continue independent work while awaiting the answer; do not silently choose a materially different outcome.
- For a plain question, investigation, or planning request, deliver the requested answer after these checks. Do not introduce changes, tests, or reviewer agents unless the task calls for them. For changes that cannot meaningfully be executed, such as prose-only instructions, use content and scenario validation and state that TDD is not applicable.

## Implement with TDD

- Start every new feature in a dedicated Git worktree and feature branch before editing. Inspect existing worktrees and choose the correct base; preserve unrelated work. Keep implementation, tests, reviews, and the final diff in that worktree. Do not commit or merge without the applicable authorization.
- Keep application behavior and acceptance tests, protocol clients, domain fixtures, and database fixtures in the implementation language (Rust for Justobox). Keep Python tests for Python automation. A deployment script may start tools, but must not become a parallel application test framework. Preserve coverage when migrating existing tests.

- Identify a minimal set of acceptance cases covering the changed behavior and material gaps, including relevant errors and boundary conditions. Follow existing public interfaces and test conventions.
- For each behavior, write the smallest failing test at the relevant public boundary. Run it before implementation and record the command and expected behavioral failure. A broken test harness or missing dependency is not the required red result; repair the harness or report the verification blocker honestly.
- Implement enough to pass, rerun the affected tests, then simplify while green. Name tests by the user-visible condition and expected result; keep transport, setup, and cleanup in reusable fixtures. Do not add assertions that merely duplicate implementation details.
- Follow repository complexity, lint, licensing, and isolation requirements. Use isolated Compose projects and disposable volumes when applicable; do not test against live user data. Run the required affected checks, including all-target Clippy with warnings denied for Rust when the repository requires it, and configured complexity checks for Python automation and tests.
- After each passing round, apply available security and simplicity review skills. If unavailable, record that and review directly: trust boundaries, authorization and tenant isolation, secrets, resource limits, failure recovery, unnecessary abstractions, duplicated state, and removable services. This self-review supplements the independent review below and does not start additional agents.

## Use one persistent reviewer agent

After implementation and relevant checks pass, start exactly one reviewer agent for the task. This skill explicitly requests delegation for this phase. That same agent owns code, security, and simplicity review and every subsequent re-review through completion. Keep its agent identifier and resume or send follow-up work to it; do not create separate reviewers by specialty or start new agents for review iterations. Use available agent tools under the environment's delegation rules; do not select another provider or model without authorization. Prefer a tool that supports follow-up with the same agent. The primary implementer retains ownership of edits and final verification.

Give the reviewer the user's outcome, acceptance criteria, applicable instructions, changed file paths and diff (including new or untracked artifacts), relevant existing code/docs, and verification evidence. Ask it to inspect independently rather than endorse the implementer's conclusions. Use a read-only reviewer and a stable change snapshot. It must return findings to the primary implementer and must not spawn agents or edit shared files.

The same reviewer covers both areas:

- **Code and simplicity:** Check correctness, regressions, acceptance coverage, compatibility with code and docs, complexity, maintainability, and simplicity. Look for unused abstractions, duplicated state, and unnecessary services. For instruction-only changes, exercise realistic scenarios and check routing, scope, and completion behavior.
- **Security:** Check changed trust boundaries, authorization and tenant isolation, untrusted input, credentials and logging, resource limits, dependency/license changes where applicable, and failure recovery. For skills and automation instructions, also check scope expansion, permission bypass, prompt injection, unsafe actions, and claims of verification without evidence.

Require findings with severity, exact location, concrete failure or attack scenario, and recommended correction or regression coverage. Ask for an explicit no-findings result when appropriate, plus checks performed and remaining limitations for both areas.

If independent agent tools are unavailable or prohibited, or the original reviewer cannot be resumed for a required re-review, disclose the missing review, perform clearly labeled self-review, and report the task as review-blocked. Do not silently create a replacement reviewer, claim independent approval, or claim full completion. Continue work that remains possible without the missing capability.

## Close the feedback loop

- Triage every finding against the task and evidence. Fix valid findings; explain rejected findings with evidence. Raise unresolved product decisions with the user instead of discarding them.
- For a behavioral defect, first reproduce it with a failing regression test when applicable, then fix it and rerun affected checks. Use scenario/content validation for instruction-only corrections.
- After fixes, send the updated snapshot, related changes, verification evidence, and finding dispositions back to the same reviewer agent. It owns every review iteration and checks fixes plus their effects on code, security, and simplicity. Do not spawn a new agent for re-review. If environment rules prevent reuse, report the review blocker instead of creating more agents.
- Stop iterating when the final changes have no unresolved actionable findings and applicable checks pass. If a genuine blocker, unavailable capability, or unresolved user decision prevents that, report the outstanding work and do not label the task complete. Do not expand scope or retry indefinitely to manufacture a green result.
- Before finishing, confirm the original acceptance conditions, required verification, the single reviewer's code and security review of the final snapshot, and disposition of all findings against the final changes. Report the result, test evidence, review outcome, and material limitations concisely. Do not publish, deploy, merge, or send external messages unless the task authorizes those actions.

## Present the final diff and confirm the commit

- After verification and reviews pass, show the final diff for this task, including new files, and name the branch that would receive the commit. Keep unrelated working-tree changes out of the proposed commit.
- End with: "Do you confirm committing these changes to branch `<branch>`?" Wait for explicit confirmation before committing. If the user already explicitly authorized committing these same changes to that branch, proceed without asking again. A previous task's commit approval does not authorize this task's commit.
- If no branch is checked out, ask which branch to use before committing. If confirmation is declined or pending, leave the changes uncommitted and report that state. If the proposed changes or destination branch change materially, present the updated diff and obtain confirmation for the new scope.
