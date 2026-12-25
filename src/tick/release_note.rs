//! The unified release note (spec 05 §12): with `release.note_writer`, the
//! first candidate of a release gets a task « Write the unified release
//! note », and with `release.note_reviewer` a review task it blocks. The last
//! of them blocks the release item, so the GO, and with it the publication,
//! waits for it through the release item's own blockers (spec 05 §8).

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use serde_json::json;

use super::identity;
use super::merge::for_tracker;
use super::release::{Candidate, section};
use super::{Report, Tick};
use crate::action_log::ActionLog;
use crate::config::Release;
use crate::method::release::findings;
use crate::method::release::prepare;
use crate::method::release::shape::Version;
use crate::method::texts;
use crate::method::vocabulary::Status;
use crate::tracker::{Item, ItemKind, NewItem, Priority, RelationKind};

/// The two steps of the unified release note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Write,
    Review,
}

impl Step {
    fn key(self) -> &'static str {
        match self {
            Step::Write => "write",
            Step::Review => "review",
        }
    }
}

/// The marker of a release's note task: one per version and step, whatever
/// the candidate.
pub fn marker(version: &str, step: Step) -> String {
    texts::marker(
        "release-note",
        &[("version", version), ("step", step.key())],
    )
}

/// The token every note-task marker starts with, whatever its version and
/// step.
const NOTE_TOKEN: &str = "spl-asdlc:release-note version=";

/// Whether a description carries the marker of a release's note task, of
/// any version and step, anywhere in it. Text anyone can paste: it only
/// says where to look; [`bridge_markers`] says whether the item is the
/// bridge's note task (ASDLC-MTSF).
pub fn is_note_task(description: &str) -> bool {
    description.contains(NOTE_TOKEN)
}

/// The note-task markers a text carries as lines of their own, hidden or
/// visible, as tokens: the form the bridge writes them in, which a marker
/// quoted inside a sentence never takes.
fn marker_lines(text: &str) -> BTreeSet<String> {
    text.lines()
        .map(str::trim)
        .filter_map(|l| {
            l.strip_prefix("<!--")
                .and_then(|l| l.strip_suffix("-->"))
                .or_else(|| l.strip_prefix('`').and_then(|l| l.strip_suffix('`')))
                .map(str::trim)
        })
        .filter(|tok| tok.starts_with(NOTE_TOKEN))
        .map(str::to_string)
        .collect()
}

/// The note-task markers by which `i` is the bridge's own note task of the
/// release `release` (ASDLC-MTSF), as tokens; empty when it is not one. The
/// item must be a child of the release, and its description must carry the
/// marker as a line of its own, the marker the bridge's identity comment on
/// it carries too: the bridge posts that comment as it creates the task
/// (`identity::create`), and nobody else writes as the bridge. A marker
/// pasted into a person's item, a hand-laid blocker or another child of the
/// release, makes it no note task: it neither stops holding the GO nor gets
/// closed with the release. The comments are read only for an item that
/// carries such a line.
pub fn bridge_markers(t: &Tick, i: &Item, release: &str) -> Result<BTreeSet<String>, String> {
    if i.parent.as_deref() != Some(release) {
        return Ok(BTreeSet::new());
    }
    let described = marker_lines(&i.description);
    if described.is_empty() {
        return Ok(described);
    }
    let said: BTreeSet<String> = t
        .tracker
        .comments(&i.key)
        .map_err(|e| format!("the comments of {}: {e}", i.key))?
        .iter()
        .filter(|c| c.by_bridge)
        .flat_map(|c| marker_lines(&c.body))
        .collect();
    Ok(described.intersection(&said).cloned().collect())
}

/// The paths of the release's note in the repository: the CHANGELOG, and the
/// version's own notes file with `release.changelog_dir`. With a writer
/// configured they are bookkeeping after the candidate (spec 05 §8): the
/// unified note is written on the release branch after the cut.
pub fn note_paths(release: &Release, version: &str) -> Vec<String> {
    let mut out = vec![crate::prepare::CHANGELOG.to_string()];
    if let Some(dir) = &release.changelog_dir {
        out.push(format!("{}/{version}.md", dir.trim_end_matches('/')));
    }
    out
}

/// The longest text, in characters, a release note may carry in one
/// language: a note for the person who uses the product, not a dump.
pub const NOTE_MAX_CHARS: usize = 20_000;

/// The forms of installation identifiers no committed release note carries
/// (ASDLC-8D5N): the patterns of `scripts/check-no-instance-names.sh`
/// (BR-ASDLC-001), one by one, each with what it finds. The GO commits the
/// note on the release branch through no PR, so no `guards` check ever reads
/// it: the bridge reads it instead, before it commits it.
const INSTANCE_FORMS: [(&str, &str); 6] = [
    (
        r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}",
        "an e-mail address",
    ),
    (r"/home/[a-z][a-z0-9_-]*", "a Linux home path"),
    (r"/Users/[A-Za-z][A-Za-z0-9_-]*", "a macOS home path"),
    (
        r"(^|[^0-9])[0-9]{9,}([^0-9]|$)",
        "a 9+-digit account or chat id",
    ),
    (
        r"\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b",
        "a uuid",
    ),
    (r"\b[a-z0-9-]+\[bot\]", "a GitHub App bot login"),
];

static FORMS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    INSTANCE_FORMS
        .iter()
        .map(|(p, what)| (Regex::new(p).expect("an instance form"), *what))
        .collect()
});

/// A long hexadecimal hash (a commit id, a checksum): its digit runs are no
/// account id, as the script says.
static HASH: LazyLock<Regex> = LazyLock::new(|| Regex::new("[0-9a-fA-F]{32,}").unwrap());

/// The forbidden-words environment variable the script reads, comma
/// separated, as [`parse_forbidden_words`] reads it for the bridge
/// (ASDLC-8D5N).
pub const FORBIDDEN_WORDS_ENV: &str = "SPL_ASDLC_FORBIDDEN_WORDS";

/// The words `raw` lists, comma separated, each trimmed; empty when `raw` is
/// `None` or lists nothing (the host sets none, `SPL_ASDLC_FORBIDDEN_WORDS`
/// unset), exactly as `scripts/check-no-instance-names.sh` reads it.
pub fn parse_forbidden_words(raw: Option<&str>) -> Vec<String> {
    raw.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether `word` is in `text` as a whole word, case-insensitively, as the
/// script's `grep -niwF` reads it: an occurrence counts when the character
/// before it and the one after it, if any, are not word characters (letter,
/// digit, underscore). Not `\b`: a word that starts or ends with a non-word
/// character (`@handle`, `login]`, `host.example.`) has no `\b` boundary
/// next to a space, and `grep -w` still finds it (ASDLC-6EWP).
fn carries_word(text: &str, word: &str) -> bool {
    Regex::new(&format!(r"(?i)(?:\A|\W){}(?:\W|\z)", regex::escape(word)))
        .is_ok_and(|re| re.is_match(text))
}

/// What instance identifier forms and forbidden words `text` carries, each
/// said once; forms line by line as the script reads a file, forbidden words
/// over the whole text. Empty when none.
fn instance_forms(text: &str, forbidden_words: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = HASH.replace_all(line, "");
        for (re, what) in FORMS.iter() {
            if re.is_match(&line) && !found.iter().any(|f| f == what) {
                found.push((*what).to_string());
            }
        }
    }
    for word in forbidden_words {
        if carries_word(text, word) {
            let said = format!("the word \"{word}\"");
            if !found.contains(&said) {
                found.push(said);
            }
        }
    }
    found
}

/// The release note approved in its step (ASDLC-7RBK): the step's result,
/// `{"en": …, "fr": …}`, each a non-empty text of at most
/// [`NOTE_MAX_CHARS`] characters that carries no installation identifier
/// form (ASDLC-8D5N).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approved {
    pub en: String,
    pub fr: String,
}

impl Approved {
    /// The note a step's result carries; `Err` says what it lacks or what
    /// it must not carry, never quoting the text itself. `forbidden_words`
    /// is the host's `SPL_ASDLC_FORBIDDEN_WORDS`
    /// ([`parse_forbidden_words`]), checked exactly as
    /// `scripts/check-no-instance-names.sh` checks a pull request
    /// (ASDLC-8D5N): the GO commits this note through no PR, so no guard
    /// otherwise ever reads it for these words.
    pub fn parse(value: &serde_json::Value, forbidden_words: &[String]) -> Result<Self, String> {
        let text = |key: &str| {
            let t = value
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .ok_or_else(|| format!("the release note has no `{key}` text"))?;
            let chars = t.chars().count();
            if chars > NOTE_MAX_CHARS {
                return Err(format!(
                    "the release note's `{key}` text is {chars} characters long, more than the {NOTE_MAX_CHARS} a note may carry"
                ));
            }
            let forms = instance_forms(t, forbidden_words);
            if !forms.is_empty() {
                return Err(format!(
                    "the release note's `{key}` text carries {}: a committed note names no installation (BR-ASDLC-001); write it again without",
                    forms.join(", ")
                ));
            }
            Ok(t.to_string())
        };
        Ok(Self {
            en: text("en")?,
            fr: text("fr")?,
        })
    }

    /// The version's section with this note under `heading`.
    pub fn section(&self, heading: &str) -> String {
        format!("{heading}\n\n{}\n\n{}\n", self.en, self.fr)
    }
}

/// The files the GO commits (ASDLC-7RBK): each of `paths` ([`note_paths`]), with the
/// version's section of `changelog` (the CHANGELOG the cut wrote, read at the
/// candidate) replaced by the approved note under the same heading.
pub fn committed_files(
    paths: &[String],
    version: Version,
    changelog: &str,
    note: &Approved,
) -> Result<Vec<(String, String)>, String> {
    let current = prepare::section_of(changelog, version).ok_or_else(|| {
        format!(
            "{} has no section for {version}: the cut did not prepare it",
            crate::prepare::CHANGELOG
        )
    })?;
    let heading = current.lines().next().unwrap_or_default();
    let section = note.section(heading);
    Ok(paths
        .iter()
        .map(|path| {
            let text = if path == crate::prepare::CHANGELOG {
                prepare::insert(Some(changelog), version, &section)
            } else {
                section.clone()
            };
            (path.clone(), text)
        })
        .collect())
}

/// The task title of a step.
pub fn title(step: Step, version: &str) -> String {
    match step {
        Step::Write => format!("Write the unified release note of {version}"),
        Step::Review => format!("Review the unified release note of {version}"),
    }
}

/// The task description of a step: its contract and its protocol.
pub fn body(step: Step, release: &str, version: &str, branch: &str, paths: &[String]) -> String {
    let files = paths
        .iter()
        .map(|p| format!("`{p}`"))
        .collect::<Vec<_>>()
        .join(" and ");
    let work = match step {
        Step::Write => format!(
            "## Goal\n\n\
             One release note for {version}, written for the user, in place of the tickets' notes put one after the other.\n\n\
             ## What to do\n\n\
             1. Read the release note the cut prepared for {version} on the release branch `{branch}`: its section in {files}, and the release item {release}, whose `## Release note` lists each ticket by its own note.\n\
             2. Rewrite it as one digestible note: tickets about the same thing merged into one entry, in the words of the person who uses the product, without ticket ids or internal vocabulary.\n\
             3. Commit it on `{branch}`, in {files} only, the version's heading kept: through a PR whose base is `{branch}` and which changes nothing else, naming this item.\n\
             4. Tick the box below when you mark the PR ready, before its merge: the bridge merges a PR only once its ticket ticks every box, and returns it to draft otherwise.\n\n\
             ## Non-goals\n\n\
             No change to any other file, no change to the version, no new candidate: the GO reads the note at the branch's tip.\n\n\
             ## Acceptance criteria\n\n\
             - [ ] The unified note of {version} is on `{branch}`, in {files}.\n\n\
             ## What closes this item\n\n\
             The bridge merges the PR, and this item goes To Deploy: from then on the GO no longer waits for it, and the release's closure closes it once the release is published. Should this item be a task, mark it Done once the note is on `{branch}`.\n"
        ),
        Step::Review => format!(
            "## Goal\n\n\
             The unified release note of {version} approved before its publication.\n\n\
             ## What to do\n\n\
             1. Read the unified note on the release branch `{branch}`, in {files}.\n\
             2. Approve it: mark this task Done. To change it, change it on `{branch}` as the writing task says, then mark this task Done.\n\n\
             ## Non-goals\n\n\
             No change to any other file.\n\n\
             ## Acceptance criteria\n\n\
             - [ ] The unified note of {version} on `{branch}` is approved.\n"
        ),
    };
    format!(
        "{work}\n## Business rules\n\n{absence}\n\n## Release note\n\n{note}\n\n\
         The release {release} is not published until this item is done.\n\n{}\n\n{}\n",
        texts::KEEP_MARKER,
        marker(version, step),
        absence = crate::method::business_rules::ABSENCE_DECLARATION,
        note = texts::INTERNAL_RELEASE_NOTE,
    )
}

/// The note tasks of the release, created at its first candidate, then
/// related: writing blocks review, and each blocks the release item, so
/// neither can be closed around the other. Whether every task found is in
/// place with its relations: `false` holds the GO this tick.
/// A task found again by its marker is never created twice; a relation
/// already there is not written again. Tasks are created at the first
/// candidate only (`create`): a writer configured while a release is in
/// flight takes effect at the next release. Without a writer, nothing.
#[allow(clippy::too_many_arguments)]
pub fn ensure(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    item: &Item,
    children: &[Item],
    c: &Candidate,
    branch: &str,
) -> bool {
    let create = c.pass() == 1;
    let release = section(t);
    let Some(writer) = &release.note_writer else {
        return true;
    };
    let version = c.version.to_string();
    let paths = note_paths(release, &version);
    let mut steps = vec![(Step::Write, writer)];
    if let Some(reviewer) = &release.note_reviewer {
        steps.push((Step::Review, reviewer));
    }
    let mut keys = Vec::new();
    for (step, who) in steps {
        let m = marker(&version, step);
        let found = match identity::find(t, log, report, children, &m, |ch| {
            texts::has_marker(&ch.description, &m)
        }) {
            Ok(f) => f,
            Err(e) => {
                t.unreadable(report, &item.key, e);
                return false;
            }
        };
        let key = match found.as_slice() {
            [one] => one.key.clone(),
            [] if !create => return true,
            [] => {
                let assignee = t.tracker.user(who).ok();
                let made = identity::create(
                    t,
                    log,
                    report,
                    &item.key,
                    &format!("create \"{}\"", title(step, &version)),
                    json!({"step": step.key(), "assignee": assignee.as_ref().map(|u| u.name.as_str())}),
                    &NewItem {
                        title: title(step, &version),
                        description: for_tracker(
                            t,
                            &body(step, &item.key, &version, branch, &paths),
                        ),
                        labels: Vec::new(),
                        status: Status::Ready,
                        // It holds the GO: urgent, as every item that does.
                        priority: Some(Priority::Urgent),
                        assignee,
                        parent: Some(item.key.clone()),
                        kind: ItemKind::Task,
                    },
                );
                match made {
                    Some(i) => i.key,
                    None => return false,
                }
            }
            many => {
                let keys: Vec<&str> = many.iter().map(|i| i.key.as_str()).collect();
                t.unreadable(
                    report,
                    &item.key,
                    format!(
                        "several {} tasks for {version}: {}",
                        step.key(),
                        keys.join(", ")
                    ),
                );
                return false;
            }
        };
        keys.push(key);
    }
    let mut ok = true;
    if let [write, review] = keys.as_slice() {
        ok &= block(t, log, report, write, review);
    }
    for key in &keys {
        ok &= block(t, log, report, key, &item.key);
    }
    ok
}

/// `a` blocks `b`, unless it already does; whether it does now.
fn block(t: &Tick, log: &mut ActionLog, report: &mut Report, a: &str, b: &str) -> bool {
    let present = match t.tracker.relations(b) {
        Ok(r) if r.cut => {
            t.unreadable(
                report,
                b,
                "the relation list is cut: whether the note task blocks it cannot be told",
            );
            return false;
        }
        Ok(r) => r
            .blocked_by
            .into_iter()
            .any(|r| r.other.eq_ignore_ascii_case(a)),
        Err(e) => {
            t.unreadable(report, b, format!("relations: {e}"));
            return false;
        }
    };
    if present {
        return true;
    }
    let mut blockers_of = |x: &str| -> Result<Vec<String>, String> {
        t.tracker
            .relations(x)
            .map(|r| r.blocked_by.into_iter().map(|r| r.other).collect())
            .map_err(|e| e.to_string())
    };
    if let Err(e) = findings::may_block(a, b, &mut blockers_of) {
        t.unreadable(report, a, format!("{a} cannot block {b}: {e}"));
        return false;
    }
    t.act(
        log,
        report,
        a,
        &format!("relate Blocks {b}"),
        json!({}),
        || {
            t.tracker
                .relate(a, b, RelationKind::Blocks)
                .map_err(|e| e.to_string())
        },
    )
    .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::method::texts::tests::refined;

    fn note_body(step: Step) -> String {
        body(
            step,
            "ABC-1",
            "1.2.0",
            "release/1.2.0",
            &["CHANGELOG.md".to_string()],
        )
    }

    /// Each note task is refined as it is created: nobody completes its
    /// contract by hand (ASDLC-DJCU).
    #[test]
    fn each_note_task_is_refined_as_it_is_created() {
        for step in [Step::Write, Step::Review] {
            let b = note_body(step);
            assert_eq!(refined(&b), Ok(()), "{b}");
            assert!(texts::has_marker(&b, &marker("1.2.0", step)));
            assert!(is_note_task(&b));
        }
        assert!(!is_note_task(crate::method::release::note::START));
    }

    fn approved() -> Approved {
        Approved::parse(
            &serde_json::json!({"en": "You can now ship.", "fr": "Vous pouvez livrer."}),
            &[],
        )
        .unwrap()
    }

    /// The approved note replaces the version's section under its heading,
    /// in the CHANGELOG and in the version's own file, and nothing else.
    #[test]
    fn the_approved_note_replaces_the_version_section_in_every_note_file() {
        let changelog = "# Changelog\n\n## [1.2.0](u) (2026-10-05)\n\n### Features\n\n* a\n\n## 1.1.0 (2026-09-01)\n\n* old\n";
        let paths = ["CHANGELOG.md".to_string(), "notes/1.2.0.md".to_string()];
        let v = Version::parse("1.2.0").unwrap();
        let files = committed_files(&paths, v, changelog, &approved()).unwrap();
        let written: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(written, ["CHANGELOG.md", "notes/1.2.0.md"]);
        let section = "## [1.2.0](u) (2026-10-05)\n\nYou can now ship.\n\nVous pouvez livrer.\n";
        assert_eq!(
            files[0].1,
            format!("# Changelog\n\n{section}\n## 1.1.0 (2026-09-01)\n\n* old\n")
        );
        assert_eq!(files[1].1, section);
        // Written twice, the same files: the GO's pass is idempotent.
        let again = committed_files(&paths, v, &files[0].1, &approved()).unwrap();
        assert_eq!(again, files);
    }

    #[test]
    fn a_note_without_both_languages_is_refused() {
        assert!(Approved::parse(&serde_json::json!({"en": "x"}), &[]).is_err());
        assert!(Approved::parse(&serde_json::json!({"en": " ", "fr": "y"}), &[]).is_err());
        assert!(Approved::parse(&serde_json::json!("x"), &[]).is_err());
    }

    /// The bridge's list of forms is the script's, pattern for pattern: one
    /// rule, read in CI on the tree and by the bridge on the note (ASDLC-8D5N).
    #[test]
    fn the_note_is_read_for_the_very_forms_check_no_instance_names_refuses() {
        let script = include_str!("../../scripts/check-no-instance-names.sh");
        let listed: Vec<&str> = script
            .lines()
            .map(str::trim)
            .filter_map(|l| l.strip_prefix('\''))
            .filter_map(|l| l.split_once('\'').map(|(p, _)| p))
            .filter(|p| !p.is_empty())
            .collect();
        let ours: Vec<&str> = INSTANCE_FORMS.iter().map(|(p, _)| *p).collect();
        assert_eq!(ours, listed);
    }

    /// Each form is refused in either language and named, never quoted; a
    /// long hash is no account id; a text over the bound is refused.
    #[test]
    fn a_note_carrying_an_instance_form_or_too_long_is_refused() {
        let ok = "Vous pouvez livrer.";
        let samples = [
            (
                format!("{}@{}", "someone", "example.org"),
                "an e-mail address",
            ),
            (format!("{}/{}", "/home", "someone/x"), "a Linux home path"),
            (format!("{}/{}", "/Users", "Someone/x"), "a macOS home path"),
            (
                format!("chat {}{}", "12345", "67890"),
                "a 9+-digit account or chat id",
            ),
            (
                format!("{}-0000-4000-8000-{}", "0123abcd", "abcdef012345"),
                "a uuid",
            ),
            (
                format!("{}[{}]", "some-app", "bot"),
                "a GitHub App bot login",
            ),
        ];
        for (sample, what) in &samples {
            for key in ["en", "fr"] {
                let mut v = serde_json::json!({"en": ok, "fr": ok});
                v[key] = serde_json::json!(format!("Fixed for {sample} today."));
                let e = Approved::parse(&v, &[]).unwrap_err();
                assert!(e.contains(&format!("`{key}` text carries {what}")), "{e}");
                assert!(!e.contains(sample.as_str()), "{e}");
            }
        }
        let digits = format!("{}{}", "01234", "56789");
        let hash = format!("{}abcdef", digits.repeat(4));
        let v = serde_json::json!({"en": format!("Built from {hash}."), "fr": ok});
        assert!(Approved::parse(&v, &[]).is_ok());
        let long = "a".repeat(NOTE_MAX_CHARS + 1);
        let e = Approved::parse(&serde_json::json!({"en": ok, "fr": long}), &[]).unwrap_err();
        assert!(e.contains("`fr` text is"), "{e}");
        let max = "é".repeat(NOTE_MAX_CHARS);
        assert!(Approved::parse(&serde_json::json!({"en": max, "fr": ok}), &[]).is_ok());
    }

    /// A forbidden word is refused like an instance form: named once, in
    /// either language, the note never quoted; the product's own slug is no
    /// bar, since the host never lists it (ASDLC-8D5N).
    #[test]
    fn a_note_carrying_a_forbidden_word_is_refused() {
        let words = parse_forbidden_words(Some(" Acme , Someone "));
        assert_eq!(words, vec!["Acme".to_string(), "Someone".to_string()]);
        let ok = "Vous pouvez livrer.";
        for key in ["en", "fr"] {
            let mut v = serde_json::json!({"en": ok, "fr": ok});
            v[key] = serde_json::json!("Fixed by someone on the Acme team today.");
            let e = Approved::parse(&v, &words).unwrap_err();
            assert!(
                e.contains(&format!("`{key}` text carries the word \"Acme\"")),
                "{e}"
            );
            assert!(
                !e.contains("Fixed by someone"),
                "the note is never quoted: {e}"
            );
        }
        // Case-insensitive, whole word: "someones" is not "Someone".
        let v = serde_json::json!({"en": "Written for someones to read.", "fr": ok});
        assert!(Approved::parse(&v, &words).is_ok());
        // No list configured: the same text is approved.
        let v = serde_json::json!({"en": "Fixed by someone on the Acme team today.", "fr": ok});
        assert!(Approved::parse(&v, &[]).is_ok());
    }

    /// The writer ticks the box when the PR goes ready, before its merge,
    /// as a gate-fix ticket says.
    #[test]
    fn the_writing_task_says_to_tick_the_box_when_the_pr_goes_ready() {
        let b = note_body(Step::Write);
        assert!(
            b.contains("Tick the box below when you mark the PR ready, before its merge"),
            "{b}"
        );
        assert!(!b.contains("Mark this task Done once the note"), "{b}");
    }
}
