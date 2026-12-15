---
status: accepted
---

# Publish Pages from a branch

Artifact deployments do not add repository activity, so scheduled work can be disabled while the published site keeps running. Rendering therefore uploads one `发布产物` artifact, and a separate publishing job turns it into an orphan commit on `gh-pages`. The branch keeps only the latest deployment, force pushes replace its single commit, and a successful publish refreshes repository activity.

The branch includes `CNAME` and `.nojekyll` because every orphan commit replaces the complete published tree. Artifact uploads remain useful for short-term diagnostics and rollback, but GitHub Pages reads from `gh-pages` after this switch.
