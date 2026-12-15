---
status: superseded by ADR-0010
---

# Provide plain and rich web renderers

The reading experience needs both a dependable no-JavaScript baseline and room for richer interaction, so rendering exposes two web renderers over the same site model: `plain` generates static HTML without JavaScript and remains the default, while `rich` adds prerendered HTML with progressive JavaScript enhancements and must be selected explicitly until it has been validated. Both use the existing public paths so choosing a renderer does not move URLs; `rich` may add hashed asset files.
