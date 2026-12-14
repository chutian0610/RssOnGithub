---
status: accepted
---

# Use full-hash entry IDs

Entry pages become permanent addresses, so truncated hashes would trade a shorter URL for avoidable collision risk over the project's lifetime. An entry ID is the lowercase hexadecimal SHA-256 digest of `source_id`, a newline, and the original URL. The ID is independent of title changes and distinguishes entries from different sources that share a URL.
