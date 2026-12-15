---
status: accepted
---

# Publish rich site under the project base path

`github.victorchu.info` is already occupied by the blog at the domain root, so this project's Pages URL is `https://github.victorchu.info/RssOnGithub/`. The rich renderer therefore keeps `base: '/RssOnGithub'` and emits `/RssOnGithub/assets/...`; a root-relative `/assets/...` request resolves against the blog instead of this project. Plain HTML keeps its relative public paths, while a dedicated subdomain would require a separate DNS and Pages decision.
