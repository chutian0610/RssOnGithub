---
status: accepted
---

# Use prerendered Astro for the rich renderer

The rich renderer needs maintainable componentized templates and meaningful HTML before JavaScript runs, so it uses Astro with prerendering. Browser JavaScript progressively enhances that HTML for interactions such as filtering and reading aids; it does not turn the site into a client-side application that reads the site model at request time. This keeps the published pages resilient while allowing a richer experience than the plain renderer.
