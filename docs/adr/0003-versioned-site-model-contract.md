---
status: accepted
---

# Use a versioned site model contract

Alternative renderers need a stable input that can evolve independently of private article history and rendering implementation. Collection publishes `site-model.json` with an integer `schema_version`; breaking shape changes increase the version, and optional fields do not. Renderers reject an unsupported major version instead of guessing the shape from internal state.
