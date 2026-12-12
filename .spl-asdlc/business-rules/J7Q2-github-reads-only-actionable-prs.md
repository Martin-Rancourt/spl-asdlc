# J7Q2 — GitHub reads only actionable PRs.

Status: Enforced

## Rule

A bridge pass reads a linked pull request again only while it is open, or while its merge has not yet been recorded in a published release. A resolved ticket, and a Post Deploy ticket whose linked pull requests are recorded closed or released, is tracker-only; a GitHub update such as a reopen or a new linked pull request puts it back through the normal sync.

## Evidence

ASDLC-4Y87 measured repeated reads of settled pull requests as the dominant cost of a bridge pass; the post-deploy step already reads only tracker contracts.

## Test

`src/sync.rs::needs_github` filters the persisted followed set from tracker facts before a GitHub batch read. `src/sync/tests.rs` proves that many settled Post Deploy tickets cause no PR batch read, while an open PR and an unpublished merge stay followed. The release-cycle tests prove that the tracker-only post-deploy pass still moves a ticket to Done when its boxes are checked.
