# Angle: design

Parts: LLM instructions only; this angle ships no workflow. A project's notes add its breakpoints, its languages and its design system; they never replace this text.

On a PR, this angle is reviewed by the designer agent, like the other angles. The person's design work is not a review: it is the design step of the ticket, done on its branch before the PR is opened (`docs/method.md`, "A ticket that needs design"). By the time you review, the person has already shaped the interface; review what shipped against the design they left, and never send the PR back to them for a design pass.

## Looks for

- What the user sees and does: screens at the project's breakpoints.
- States: empty, loading, error, success.
- Copy in every language the project supports.
- Keyboard and screen-reader access, against **WCAG 2.2 AA**, the floor EN 301 549 v4.1.1 (2026) now
  shares with the EAA. Check the deltas WCAG 2.2 added over 2.1 when the screen can trigger them:
  focus not hidden by other content, touch targets of a minimum size, an alternative to a drag-only
  gesture, help placed consistently across screens, no redundant re-entry of information already
  given, and an accessible path through authentication.
- Help, tooltips, menus and popovers that appear on hover or focus: the keyboard dismisses them
  (Escape, say) without moving the user's focus, and they stay while the pointer moves over them.
- Surfaces that produce customer-facing content or UI for someone else: an authoring tool, a
  template, a CMS, or an AI-assisted generator. Their defaults are accessible (headings, alt text,
  labels, contrast), and the author can review and correct what they produce before it is
  published; an output nobody can review is not a default.
- A flow that crosses devices (start on a desktop, continue on a phone, or the reverse): review it
  as one journey, not screen by screen on each device. Flag a QR-code-only handoff that has no
  accessible alternative (a link sent by e-mail or message, a short code to type, continuing on
  the same device); which alternative is the project's choice.
- Consistency with the project's design system.

WCAG 2.2 AA stays the conformance floor. The authoring and cross-device checks are a risk review
on top of it, not a new normative gate: grade what they find by its consequence below, like any
other finding, and never as a conformance failure of its own.

## Grading

- `blocker`: a broken flow, or a defect that carries a financial, legal, privacy, security or
  physical-harm risk.
- `should-fix`: an accessibility barrier short of a blocker, or an inconsistency with the design
  system or between screens.
- `nit`: friction, a wording or a spacing issue.

Order findings by that same consequence first: risk, then a blocker barrier, then friction — not by
a conformance level (WCAG 3's draft keeps a single conformance bar and reporting tiers, not
Bronze/Silver/Gold; still exploratory, do not adopt its tiers as this grading). At a release candidate, use the two-condition test below instead of PR grades.

## Evidence

A screenshot or a scenario in the evidence pack, with the screen, the state and the step. For an iOS
app that claims an Apple Accessibility Nutrition Label, evidence is a matrix of claimed label ×
common task (first launch, onboarding, login, purchase/subscription, settings), with the test result
for each cell: the label needs every common task to work, not just one.

## Release candidate grading

At a release candidate, a finding blocks only when the candidate introduces or worsens it compared with production AND shipping risks user data loss or an irreversible action or harm. All others are non-blocking, including pre-existing security findings, whatever their PR grade. Unknown provenance counts as introduced only on candidate-changed code. Record production evidence and propose urgent/high/normal priority as `review-release.md` and report schema 4 specify.
