---
status: accepted
---

# Generate RSS once in render

Multiple web renderers should not own competing feed implementations, so `render` generates every source RSS once from the site model before invoking the selected web renderer. `plain` and `rich` produce only HTML and related assets. This keeps feed behavior consistent and makes renderer choice independent of subscription output.
