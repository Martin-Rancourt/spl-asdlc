# Optional webhook relay

Use this only when faster reactions are useful. Periodic polling remains required;
`tick` and existing hosts are unchanged unless they opt in. Nothing listens on the
bridge host. This ships a Cloudflare Worker and a SQLite-backed Durable Object
queue in `relay/` (see [Cloudflare's storage model](https://developers.cloudflare.com/durable-objects/concepts/what-are-durable-objects/)).

## Deploy the relay

1. Use a Cloudflare account with Workers and Durable Objects enabled and install
   the Wrangler CLI following its [installation instructions](https://developers.cloudflare.com/workers/wrangler/install-and-update/).
2. In `relay/wrangler.toml`, set `REPOSITORIES` to a comma-separated allowlist of
   installed repositories, e.g. `example-org/acme,example-org/widget`. Use a
   separate deployment and pull token per bridge installation/trust boundary.
3. From `relay/`, run `wrangler secret put WEBHOOK_SECRET` and
   `wrangler secret put PULL_TOKEN`. Generate two distinct random secrets in your
   secret manager; enter their values at the prompts, never in a tracked file.
   Keep the first for GitHub and the second for the bridge's environment.
4. Run `wrangler deploy`. The migration creates the queue namespace. Use the
   resulting HTTPS origin as `queue_url` below, without a trailing slash.
5. In the GitHub App, enable webhooks, set the URL to `<origin>/webhook`, content
   type JSON, and the secret to `WEBHOOK_SECRET`. Subscribe to available events:
   push, pull request, pull request review, pull request review thread, check run,
   check suite, workflow run, release, create, delete, issues, issue comment and
   status. Permissions follow [github-app.md](github-app.md). Ping is ignored.
   A valid signed event for a repository outside the allowlist is ignored.

The relay verifies `X-Hub-Signature-256` using HMAC-SHA256 over the raw bytes before
parsing JSON. It limits bodies to 1 MiB, drops the payload and stores only
`{"repository":"example-org/acme","kind":"push"}`. All pending events of one
repository coalesce into one durable hint; neither history nor GitHub credentials
are stored. A missed/rejected event is recovered by the next periodic poll.

## Configure and run the bridge

In the host's instance overlay, add:

```toml
[bridge]
poll_minutes = 5
queue_url = "https://relay.example.org"
queue_token = "env:SPL_ASDLC_QUEUE_TOKEN"
```

Set `SPL_ASDLC_QUEUE_TOKEN` in the host's secret environment to the relay's
`PULL_TOKEN`. The bearer token grants access to all repositories on this relay;
rotate both ends together. HTTPS is mandatory and redirects are never followed.

Run `spl-asdlc doctor --file .spl-asdlc/config.toml`: `webhook queue: ok` verifies
an authenticated, non-consuming `/health` request and queue storage access. An
unset secret or unreachable relay reports `missing` with this setup page.

Run `spl-asdlc watch --file .spl-asdlc/config.toml` under your process supervisor,
one process per repository (normal termination stops it). It ticks at startup,
then opens one WebSocket to `/events?repository=example-org/acme` and holds it
until the next periodic deadline. A hint arrives on it at once and triggers a full
tick; the delivery consumes the hint. Configure only one consumer per repository;
a crash after consumption loses only a wake, not work. Events during a tick
coalesce and wake the next pass.

The queue accepts the connection with the Durable Objects
[WebSocket Hibernation API](https://developers.cloudflare.com/durable-objects/best-practices/websockets/):
between events the object holds no request nor timer, hibernates, and bills no
duration while the bridge stays connected. Its cost is one request per connection
(one per repository and periodic interval) and the time it takes to handle each
webhook, whatever the number of repositories. A plain HTTP read of `/events` is
refused with `426`: a held HTTP request is billed as duration for as long as it
waits, which exhausts the Workers Free plan's daily duration allowance with a few
repositories.

The periodic deadline is independent of events. A queue failure (the relay down,
over a plan quota, which it answers `503`, or a closed connection) is reported and
leaves polling active, with at most one new attempt per periodic interval for
`watch` and per hour for the runner, never a reconnection loop. Connections and
requests have bounded timeouts. A tick and
network timeout can delay a periodic pass, which runs at the next opportunity.
Without queue configuration, `watch` sleeps until the next periodic tick. Existing
`tick` invocations still run exactly once. Restart `watch` after changing settings.
Do not keep a redundant timer alongside it unless intended; the existing tick
lock still prevents concurrent decisions for one repository.

An embedded host (including a tracker's runner) must explicitly integrate
`relay::pull` and `relay::Schedule`, and call its normal `job::pass` on a wake or
periodic deadline. Merely setting queue keys does not change an existing host's
scheduler. No event content enters a tick or authorizes a write.

## Verify before enabling

Run `node --test relay/worker.test.mjs` and `cargo test --locked`. Deliver an App
webhook from GitHub's recent deliveries and observe the next watch tick without
waiting for the poll interval. Stop the relay: periodic ticks must continue.
Deployment is optional; the tests do not provision a Cloudflare account.

## The published runner

For `spl-asdlc runner --file spl-asdlc-runner.toml`, put the queue settings
in that **runner file**, at the top level (not in a `[bridge]` table):

```toml
major = 1
files = ["/srv/bridge/project-a.toml", "/srv/bridge/project-b.toml"]
interval_seconds = 300
queue_url = "https://relay.example.org"
queue_token = "env:SPL_ASDLC_QUEUE_TOKEN"
```

Set the referenced environment variable in the runner service's environment.
The relay's repository allowlist must include every repository served by these
files. `spl-asdlc doctor --file spl-asdlc-runner.toml` checks authenticated queue
health for each repository without consuming hints. Without `queue_url`, it
reports `disabled; periodic polling only`.

Between periodic passes, the runner holds one queue connection per served
repository, in parallel.
A hint wakes that repository's tick and GitHub sync on the supervisor thread;
repeated hints coalesce into one pending wake per repository. Hints never supply
commands or release decisions. A wake does not reset the periodic deadline;
a pass already running finishes before the next pass starts. Queue errors are
reported once per affected configuration, which then uses periodic polling only
for an hour before one new attempt. Without a queue, the update, full pass and wait cycle
is unchanged; the local wake directory (`bridge.md`, "Local wake") works with or without one. Queue settings in project `[bridge]` tables still serve `watch`;
they do not opt the supervisor into queue consumption.
