---
status: accepted
---

# Separate collection and rendering workflows

Collection and rendering have different failure modes and change at different speeds, so the CLI owns `collect` and `render` boundaries and GitHub Actions uses independent collection and rendering workflows. Collection fetches and merges entries into article history and a versioned rendering contract. Rendering reads that contract to produce RSS and site output, which lets alternative frontend renderers be tested without rerunning collection. The tradeoff is more artifact handoff and orchestration than one combined workflow.
