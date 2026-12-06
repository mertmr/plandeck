# Agent Instructions

## PRs

Don't create docs on the repo unless specifically asked.

When a task has visual evidence (screenshots, recordings, before/after), include it in the PR. Never commit it or host it in the repo — upload with `gh` so GitHub hosts it:

```bash
gh pr create --attach /tmp/shot.png
gh pr edit <number> --attach /tmp/shot.png
gh pr comment <number> --attach /tmp/demo.mp4
```
