---
name: challenge-tdd-review
description: Challenge proposed work against existing code and documentation, implement testable changes with TDD, and close independent code and security reviews. Use for implementation and change requests; for questions or planning, apply only the relevant challenge and evidence checks.
---

# Challenge, implement, and review

The primary agent owns the task from initial assessment through fixes and final verification. Reviewers return feedback to that same implementer. Finish only when the requested outcome and applicable verification and review gates are satisfied.

Setup worktree as `worktree-<root_folder_name>-YYYYMM-DD-<feature>/`.

## Challenge before changing

- Establish the user's intended outcome and observable acceptance conditions. Inspect applicable repository instructions, relevant implementation, tests, and documentation before choosing an approach.
- Check the idea for internal contradictions, conflicts with current behavior or documentation, unnecessary complexity, duplicated capabilities, and better existing extension points. Tie objections to evidence and explain their practical effect; do not invent objections to satisfy this step.
- Resolve routine implementation choices autonomously. When competing requirements or a consequential product tradeoff cannot be resolved from context, explain the conflict and ask a focused question through the available input mechanism. Continue independent work while awaiting the answer; do not silently choose a materially different outcome.
- For a plain question, investigation, or planning request, deliver the requested answer after these checks. Do not introduce changes, tests, or reviewer agents unless the task calls for them. For changes that cannot meaningfully be executed, such as prose-only instructions, use content and scenario validation and state that TDD is not applicable.

## Implement with TDD

- Start every new feature in a dedicated Git worktree and feature branch before editing. Inspect existing worktrees and choose the correct base; preserve unrelated work. Keep implementation, tests, reviews, and the final diff in that worktree. Do not commit or merge without the applicable authorization.
- Keep application behavior and acceptance tests, protocol clients, domain fixtures, and database fixtures in the implementation language (Rust for Julim). Keep Python tests for Python automation. A deployment script may start tools, but must not become a parallel application test framework. Preserve coverage when migrating existing tests.

- Identify a minimal set of acceptance cases covering the changed behavior and material gaps, including relevant errors and boundary conditions. Follow existing public interfaces and test conventions.
- For each behavior, write the smallest failing test at the relevant public boundary. Run it before implementation and record the command and expected behavioral failure. A broken test harness or missing dependency is not the required red result; repair the harness or report the verification blocker honestly.
- Implement enough to pass, rerun the affected tests, then simplify while green. Name tests by the user-visible condition and expected result; keep transport, setup, and cleanup in reusable fixtures. Do not add assertions that merely duplicate implementation details.
- Follow repository complexity, lint, licensing, and isolation requirements. Use isolated Compose projects and disposable volumes when applicable; do not test against live user data. Run the required affected checks, including all-target Clippy with warnings denied for Rust when the repository requires it, and configured complexity checks for Python automation and tests.
- After each passing round, apply available security and simplicity review skills. If unavailable, record that and review directly: trust boundaries, authorization and tenant isolation, secrets, resource limits, failure recovery, unnecessary abstractions, duplicated state, and removable services. This self-review supplements the independent reviews below.

## Obtain two independent reviews

After implementation and relevant checks pass, start two distinct reviewer agents. This skill explicitly requests delegation for this phase. Use available agent tools under the environment's delegation rules; do not select another provider or model without authorization. The primary implementer retains ownership of edits.

Give each reviewer the user's outcome, acceptance criteria, applicable instructions, changed file paths and diff (including new or untracked artifacts), relevant existing code/docs, and verification evidence. Ask them to inspect independently rather than endorse the implementer's conclusions. Use read-only reviewers and a stable change snapshot. They must return findings to the primary implementer and must not spawn further reviewers or edit shared files.

- **Code reviewer:** Check correctness, regressions, acceptance coverage, compatibility with code and docs, complexity, maintainability, and simplicity. Look for unused abstractions, duplicated state, and unnecessary services. For instruction-only changes, exercise realistic scenarios and check routing, scope, and completion behavior.
- **Security reviewer:** Check changed trust boundaries, authorization and tenant isolation, untrusted input, credentials and logging, resource limits, dependency/license changes where applicable, and failure recovery. For skills and automation instructions, also check scope expansion, permission bypass, prompt injection, unsafe actions, and claims of verification without evidence.

Require each review to report findings with severity, exact location, concrete failure or attack scenario, and recommended correction or regression coverage. Ask for an explicit no-findings result when appropriate, plus checks performed and remaining limitations.

If independent agent tools are unavailable or prohibited, disclose the missing reviews, perform clearly labeled self-reviews, and report the task as review-blocked; do not claim independent approval or full completion. Continue work that remains possible without the missing capability.

## Close the feedback loop

- Triage every finding against the task and evidence. Fix valid findings; explain rejected findings with evidence. Raise unresolved product decisions with the user instead of discarding them.
- For a behavioral defect, first reproduce it with a failing regression test when applicable, then fix it and rerun affected checks. Use scenario/content validation for instruction-only corrections.
- After fixes, request focused re-review from the relevant reviewer, following the environment's rules for fresh review tasks. Include the updated snapshot and related changes. If a fix affects the other reviewer's area, request both reviews again. Keep the two review roles independent.
- Stop iterating when the final changes have no unresolved actionable findings and applicable checks pass. If a genuine blocker, unavailable capability, or unresolved user decision prevents that, report the outstanding work and do not label the task complete. Do not expand scope or retry indefinitely to manufacture a green result.
- Before finishing, confirm the original acceptance conditions, required verification, both independent reviews, and disposition of all findings against the final changes. Report the result, test evidence, review outcome, and material limitations concisely. Do not publish, deploy, merge, or send external messages unless the task authorizes those actions.

## Present the final diff and confirm the commit

- After verification and reviews pass, show the final diff for this task, including new files, and name the branch that would receive the commit. Keep unrelated working-tree changes out of the proposed commit.
- End with: "Do you confirm committing these changes to branch `<branch>`?" Wait for explicit confirmation before committing. If the user already explicitly authorized committing these same changes to that branch, proceed without asking again. A previous task's commit approval does not authorize this task's commit.
- If no branch is checked out, ask which branch to use before committing. If confirmation is declined or pending, leave the changes uncommitted and report that state. If the proposed changes or destination branch change materially, present the updated diff and obtain confirmation for the new scope.
