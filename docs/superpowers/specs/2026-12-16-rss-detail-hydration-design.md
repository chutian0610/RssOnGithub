# RSS detail hydration design

## Intent

Some feeds provide only summaries. RSS collection should stay lightweight by default, but a source can opt into fetching the original article body from its detail pages.

## Decision

`mode: rss` continues to read the feed for titles, links, publication dates, summaries, and feed-provided bodies. If a source configures `detail.content`, collection reuses the existing detail workflow to fetch and sanitize the original page body.

`detail.mode` is optional. It defaults to HTTP for RSS sources and preserves the current behavior of HTML/browser sources: a browser source still fetches details with the browser unless `detail.mode: http` is set explicitly.

Feed summaries previously stored as article bodies are marked as upgradeable content. When a source gains a `detail` rule, later runs refetch those entries gradually under `detail.max_per_run`. Feed-provided full bodies remain reusable.

## Goals

- Keep feed-only sources to one request.
- Reuse the existing partial-success and pending-detail behavior.
- Upgrade Querify Labs from feed summaries to full article bodies without losing its feed metadata.

## Non-goals

- Do not fetch detail pages for every RSS source automatically.
- Do not change rendering contracts or public page paths.
