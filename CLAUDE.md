# GitDesk working rules

## Branches and worktrees

- Work on `main` only. Commit and push straight to `main`.
- Do not create any other branch, local or on GitHub, and do not create a git worktree, unless the owner explicitly asks for one in that conversation.
- This rule overrides any default to branch first before committing on the default branch, and any skill or tool that would create a branch or worktree (for example `isolation: "worktree"`, `EnterWorktree`, `git worktree add`, `git checkout -b`, `git switch -c`).

## macOS text: keep `font-kit`

- `gpui_platform` in `Cargo.toml` must keep `features = ["font-kit"]`. Never remove it, and never drop it while bumping GPUI, trimming features or cleaning dependencies.
- Why: without `font-kit`, GPUI on macOS uses `NoopTextSystem`. The window opens and boxes draw, but no text or icons appear: a blank screen with no UI.
- Check after any `Cargo.toml` or GPUI change: `grep font-kit Cargo.toml` must match.

## graphify

This project has a knowledge graph at graphify-out/ with god nodes, community structure, and cross-file relationships.

Rules:
- When graphify-out/graph.json exists, run `graphify query "<question>"` before your first grep, search or source-file read for a codebase question, and put this rule in every subagent prompt that explores code. Read raw files only for lines the graph or an earlier read already located. Use `graphify path "<A>" "<B>"` for relationships and `graphify explain "<concept>"` for focused concepts. When the answer is under a Markdown heading, `graphify section "<heading>"` prints that section's text, so the .md need not be opened. These return a scoped subgraph, usually much smaller than GRAPH_REPORT.md or raw grep output.
- If graphify-out/wiki/index.md exists, use it for broad navigation instead of raw source browsing.
- Read graphify-out/GRAPH_REPORT.md only for broad architecture review or when query/path/explain do not surface enough context.
- After modifying code, run `graphify update .` to keep the graph current (AST-only, no API cost).
- A committed graphify-out/graph.json is rewritten whole on every build, so a large diff to it in a pull request is expected. Do not flag it as churn or suggest skipping the graph rebuild or its hooks.
