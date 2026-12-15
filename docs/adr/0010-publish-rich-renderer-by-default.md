---
status: accepted
---

# Publish rich renderer by default

Rich rendering has been validated by automated browser tests and the published paths stay unchanged, so collection-triggered rendering now selects `rich` without a manual override. `plain` remains the CLI default and an explicit diagnostic choice because it is easier to inspect, while `rich` provides prerendered HTML with progressive JavaScript for the live reading experience.
