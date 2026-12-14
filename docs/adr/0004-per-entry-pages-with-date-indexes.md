---
status: accepted
---

# Use per-entry pages with date indexes

A page that mixes every article published on one date does not scale as a reading page. The default renderer therefore creates one local page per entry and turns `daily/YYYY-MM-DD.html` into a date index that links to those pages. Existing date links stay addressable, while RSS continues to link directly to original articles. New links use stable entry identifiers so entries from different sources that share an original URL do not collide.
