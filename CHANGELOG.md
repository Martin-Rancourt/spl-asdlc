# Changelog

## [2.7.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v2.6.0...v2.7.0) (2026-12-26)


### Features

* **release:** open the release-note step with the angles (ASDLC-8DRJ) ([#408](https://github.com/Martin-Rancourt/spl-asdlc/issues/408)) ([3dc5c40](https://github.com/Martin-Rancourt/spl-asdlc/commit/3dc5c40beac5ca6621e57e8842c5b767b44d8edf))
* **release:** the candidate marker carries the candidate's facts (ASDLC-NPED) ([#413](https://github.com/Martin-Rancourt/spl-asdlc/issues/413)) ([fbbd390](https://github.com/Martin-Rancourt/spl-asdlc/commit/fbbd39018165ff11189f6b237fcce5e882ac1f78))
* **update:** verify the Sigstore signature of the archive's provenance attestation (ASDLC-BAJR) ([#424](https://github.com/Martin-Rancourt/spl-asdlc/issues/424)) ([082f267](https://github.com/Martin-Rancourt/spl-asdlc/commit/082f267fa62a830a9632b42f6d26eaadd475406f))


### Bug Fixes

* **auto-candidate:** a gate-fix marker needs the bridge's own identity comment (ASDLC-JSPA) ([#416](https://github.com/Martin-Rancourt/spl-asdlc/issues/416)) ([e30116b](https://github.com/Martin-Rancourt/spl-asdlc/commit/e30116b61ae7cd6e4a3cddbdb9620621316c56e3))
* **config:** name the binaries workflow and the build jobs of this repository (ASDLC-U4BT) ([#420](https://github.com/Martin-Rancourt/spl-asdlc/issues/420)) ([d545733](https://github.com/Martin-Rancourt/spl-asdlc/commit/d5457330e28010cc2debb0a50d09e1e75218dbdf))
* **escalation:** make the PR's wait reason inert in the escalation comment (ASDLC-ATGM) ([#404](https://github.com/Martin-Rancourt/spl-asdlc/issues/404)) ([7ebd29b](https://github.com/Martin-Rancourt/spl-asdlc/commit/7ebd29b8a06abf3a06c0f51970114c97cdc426ba))
* **http:** move the test module last so clippy 1.101 passes (ASDLC-Y4JA) ([#403](https://github.com/Martin-Rancourt/spl-asdlc/issues/403)) ([c0cf726](https://github.com/Martin-Rancourt/spl-asdlc/commit/c0cf726aff3b4eed730e03bb1f1e7cafd8c19992))
* **provenance:** only a release branch the cut names vouches for a release's commit (ASDLC-N8W3) ([#421](https://github.com/Martin-Rancourt/spl-asdlc/issues/421)) ([90985c8](https://github.com/Martin-Rancourt/spl-asdlc/commit/90985c843936fc6c27ad24c752eb601dea7c0803))
* **publication-alert:** a dispatch clears an alert only when its run name names the tag (ASDLC-NXXK) ([#417](https://github.com/Martin-Rancourt/spl-asdlc/issues/417)) ([3245801](https://github.com/Martin-Rancourt/spl-asdlc/commit/32458010f24a48cf63de21ea54837f5d1232978d))
* **release:** a forced GO is the configured signers', never the release item's assignee (ASDLC-24EF) ([#414](https://github.com/Martin-Rancourt/spl-asdlc/issues/414)) ([6ad9262](https://github.com/Martin-Rancourt/spl-asdlc/commit/6ad92629ad8aaf15e462732567bb6671dd088648))
* **release:** a release in trouble goes to its coordinator, never to a decision request (ASDLC-YHCF) ([#411](https://github.com/Martin-Rancourt/spl-asdlc/issues/411)) ([c9fd06b](https://github.com/Martin-Rancourt/spl-asdlc/commit/c9fd06b19b98590b506a4b6748e4f2d9131cef6a))
* **release:** an unresolvable coordinator never silences the escalation (ASDLC-PAGM) ([#415](https://github.com/Martin-Rancourt/spl-asdlc/issues/415)) ([0ae9607](https://github.com/Martin-Rancourt/spl-asdlc/commit/0ae9607de45051e817c20289bebca7d9a631de31))
* **release:** let the consolidation set a finding's irreversible_risk, and grade a data exposure (ASDLC-DU3C) ([#412](https://github.com/Martin-Rancourt/spl-asdlc/issues/412)) ([0dad0d9](https://github.com/Martin-Rancourt/spl-asdlc/commit/0dad0d93d30ee1f0fe8cb8c9dc7648dbf1e43e63))
* **release-note:** read forbidden words with grep -w boundaries (ASDLC-6EWP) ([#410](https://github.com/Martin-Rancourt/spl-asdlc/issues/410)) ([5194348](https://github.com/Martin-Rancourt/spl-asdlc/commit/5194348e2d8a2a1f810a46c06714c5d173ce3d37))
* **release-note:** say when SPL_ASDLC_FORBIDDEN_WORDS is unset (ASDLC-PRNF) ([#418](https://github.com/Martin-Rancourt/spl-asdlc/issues/418)) ([6e1c374](https://github.com/Martin-Rancourt/spl-asdlc/commit/6e1c3748a3072b441e6d52f1cebe8010f759117e))
* **release-publish:** an App trusted with the go publishes only a patch (ASDLC-KH2Y) ([#407](https://github.com/Martin-Rancourt/spl-asdlc/issues/407)) ([9736a9b](https://github.com/Martin-Rancourt/spl-asdlc/commit/9736a9bfd48c992f6534c670572d893e9da22783))


### Documentation

* **rules:** the workflow assignee receives the ticket, it holds no merge (ASDLC-ZKBG) ([#422](https://github.com/Martin-Rancourt/spl-asdlc/issues/422)) ([b9277be](https://github.com/Martin-Rancourt/spl-asdlc/commit/b9277be92e3c56a639f61957b73b88a2ed8a3963))
* **setup:** name wake/'s expected owner, group and mode for a cross-account writer (ASDLC-7D4D) ([#409](https://github.com/Martin-Rancourt/spl-asdlc/issues/409)) ([5bfc806](https://github.com/Martin-Rancourt/spl-asdlc/commit/5bfc8064392159a54cd8cb97e724dc94d48e64a6))


### Chores

* **deps:** bump taiki-e/install-action from 2.91.4 to 2.91.5 ([#401](https://github.com/Martin-Rancourt/spl-asdlc/issues/401)) ([38f54f3](https://github.com/Martin-Rancourt/spl-asdlc/commit/38f54f3bf00900287641f06a27bee2e33a4d9009))
* **deps:** bump taiki-e/install-action from 2.91.5 to 2.91.6 ([#402](https://github.com/Martin-Rancourt/spl-asdlc/issues/402)) ([195eed9](https://github.com/Martin-Rancourt/spl-asdlc/commit/195eed99352d49ac45af7ebfff290c97d14bb7ed))
* **pin:** run the method at v2.6.0, attested from its tag (ASDLC-F6B7) ([#419](https://github.com/Martin-Rancourt/spl-asdlc/issues/419)) ([f7cb726](https://github.com/Martin-Rancourt/spl-asdlc/commit/f7cb7265df3fc6415adf6531e0f505a4c856df39))


### Tests

* **update:** stage the supervisor runner in the build directory, not the shared temp dir (ASDLC-RT6Q) ([#406](https://github.com/Martin-Rancourt/spl-asdlc/issues/406)) ([93f364b](https://github.com/Martin-Rancourt/spl-asdlc/commit/93f364ba8653fe6e32ba861436d806871e1d8024))


### Continuous Integration

* **deps:** delay third-party GitHub Actions bumps by a 7-day Dependabot cooldown (ASDLC-952U) ([#405](https://github.com/Martin-Rancourt/spl-asdlc/issues/405)) ([162ab0d](https://github.com/Martin-Rancourt/spl-asdlc/commit/162ab0d3d3d7e04cd293cc11dce7d21428325991))

## [2.6.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v2.5.0...v2.6.0) (2026-12-22)

## v2.6.0

- **Release QA now blocks only on real risk.** A finding only holds up a release when it comes from the candidate itself and risks losing data or an irreversible action. Everything else — including serious pre-existing issues — becomes a high-priority or urgent follow-up ticket instead of stalling the release, so fixes ship faster and more often.
- **More reliable release consolidation.** The consolidation step now waits, from the moment a release candidate is created, for every QA angle to report in, and keeps a trace of what it waited for — closing a gap where consolidation could run before all the QA angles had finished.
- **Release notes are now screened for forbidden words before they reach the release branch.** The same check already applied to pull requests now also runs on release notes committed directly to the release branch, so a careless or malicious note can no longer leak a private name or install detail.
- Internal tooling improvements (CI dependency updates).

## v2.6.0

- **La QA de release ne bloque plus que sur un vrai risque.** Un constat ne retient une release que s'il vient du candidat lui-même et risque une perte de données ou un geste irréversible. Tout le reste — y compris des problèmes sérieux déjà en production — devient un ticket de suivi prioritaire ou urgent plutôt que de retarder la release, pour livrer les correctifs plus vite et plus souvent.
- **Consolidation de release plus fiable.** L'étape de consolidation attend désormais, dès la création d'un candidat de release, le rapport de chaque angle de QA, et garde la trace de ce qu'elle a attendu — ce qui ferme une brèche où la consolidation pouvait démarrer avant que tous les angles de QA aient terminé.
- **Les notes de release sont maintenant filtrées contre les mots interdits avant d'atteindre la branche de release.** La même vérification déjà appliquée aux pull requests s'applique désormais aussi aux notes de release committées directement sur la branche de release, pour qu'une note négligente ou malveillante ne puisse plus faire fuiter un nom privé ou un détail d'installation.
- Amélioration de l'outillage interne (mises à jour de dépendances CI).

## [2.5.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v2.4.1...v2.5.0) (2026-12-21)

This release makes the release pipeline itself more reliable and harder to fool. A gate failure caused by the CI runner no longer stalls progress for 18 minutes or risks producing two candidates on the same commit, and two simultaneous requests for a new candidate on unchanged code can no longer create duplicates either. A new candidate is never cut while a blocking security finding still waits for its fix. When a release fails to publish, the retry instructions it gives now actually work: they point to the right reference instead of one the publishing services refuse. Missing release notes are now flagged before publication instead of being silently replaced by technical text. On trackers without decision requests, a publication alert can no longer be cleared or redirected by an unrelated item someone else created. Finally, the release bridge can now react within about a second of a step it was waiting on finishing, instead of waiting up to five minutes for its next check — and a flaky internal test that could derail a release was fixed.

Cette version rend le pipeline de release lui-même plus fiable et plus difficile à tromper. Un échec de gate causé par le runner de CI ne bloque plus la release pendant 18 minutes et ne risque plus de produire deux candidates sur le même commit ; deux demandes simultanées de nouvelle candidate sur un code inchangé ne peuvent plus non plus en créer en double. Une nouvelle candidate n'est jamais coupée tant qu'une trouvaille de sécurité bloquante attend encore son correctif. Quand une release échoue à se publier, les instructions de reprise fonctionnent maintenant réellement : elles pointent vers la bonne référence plutôt que vers une que les services de publication refusent. Une note de version manquante est désormais signalée avant la publication plutôt que d'être remplacée en silence par du texte technique. Sur les trackers sans demandes de décision, une alerte de publication ne peut plus être levée ou redirigée par un item sans lien ajouté par quelqu'un d'autre. Enfin, le pont de release peut maintenant réagir en environ une seconde après une étape qu'il attendait, au lieu d'attendre jusqu'à cinq minutes son prochain passage — et un test interne instable qui pouvait faire dérailler une release a été corrigé.

## [2.4.1](https://github.com/Martin-Rancourt/spl-asdlc/compare/v2.4.0...v2.4.1) (2026-12-21)

v2.4.1 fixes two reliability issues in the release runner:

- After installing a new version on its own, the runner now restarts on that version right away, so the new behaviour applies without anyone restarting the service by hand.
- When a workflow version update is pending in a repository, everything else keeps moving as usual there — PRs still get reviewed and merged, tickets still advance. Only a new release cut waits for the update to land.

This release also includes internal tooling maintenance.

La v2.4.1 corrige deux problèmes de fiabilité du runner de release :

- Après avoir installé une nouvelle version tout seul, le runner redémarre maintenant aussitôt sur cette version, afin que le nouveau comportement s'applique sans qu'on ait à redémarrer le service à la main.
- Quand une mise à jour de version des workflows est en attente dans un dépôt, tout le reste continue de bouger normalement — les PR sont toujours revues et fusionnées, les tickets avancent toujours. Seule une nouvelle coupe de release attend que la mise à jour arrive.

Cette version inclut aussi de la maintenance d'outillage interne.

## [2.4.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v2.3.0...v2.4.0) (2026-12-17)

### v2.4.0

**New**
- A release owner can now allow one more candidate once the maximum is reached, from any tracker.

**Fixed**
- Pull requests that change a workflow with a self-hosted runner or an empty dispatch choice are no longer refused by mistake.

**Also**
- The setup guide now recommends grouping the method's own dependency updates so each release opens a single pull request, instead of one per workflow file.

Stability and maintenance improvements.

### v2.4.0

**Nouveau**
- Le responsable d'une release peut maintenant autoriser un candidat de plus quand le maximum est atteint, depuis n'importe quel tracker.

**Corrigé**
- Les pull requests qui modifient un workflow avec un runner self-hosted ou un choix de déclenchement vide ne sont plus refusées par erreur.

**Aussi**
- Le guide d'installation recommande maintenant de regrouper les mises à jour de dépendances de la méthode, pour que chaque release ouvre une seule pull request plutôt qu'une par fichier de workflow.

Améliorations de stabilité et de maintenance.

## [2.3.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v2.2.0...v2.3.0) (2026-12-16)

## v2.3.0-rc.1

- Stalled release items no longer wait in silence: when the release process can't move something forward on its own, it now hands it to a named owner right away.
- Dependency update PRs merge themselves automatically once they're green; the ones that need a closer look go straight to the right person instead of sitting unassigned.
- Pull requests that touch a workflow with a self-hosted runner or an empty dispatch choice are no longer rejected by mistake.
- The release coordinator is no longer asked to consolidate a candidate before all of its reviews are actually in.
- Review steps for a release close automatically once it ships, so nobody is asked to work on a release that's already out.
- The automated pin-update PR now keeps every workflow reference in sync, including composite actions, so repos don't get stuck half-updated.
- A few internal reliability fixes: a safer break-glass publish path and a flaky CI test fixed.

## v2.3.0-rc.1

- Les éléments de release bloqués n'attendent plus en silence : quand le processus ne peut plus les faire avancer seul, il les confie aussitôt à une personne désignée.
- Les PR de mise à jour de dépendances se fusionnent automatiquement dès qu'elles sont vertes ; celles qui demandent un regard de plus près sont assignées directement à la bonne personne au lieu de rester sans propriétaire.
- Les pull requests qui touchent un workflow avec un runner self-hosted ou un choix de déclenchement vide ne sont plus refusées par erreur.
- Le coordinateur de release n'est plus sollicité pour consolider une candidate avant que toutes ses revues soient vraiment rendues.
- Les étapes de revue d'une release se ferment automatiquement une fois qu'elle est publiée : plus personne n'est sollicité pour une release déjà sortie.
- La PR automatique de mise à jour des pins garde maintenant toutes les références de workflow synchronisées, actions composites incluses, pour éviter des dépôts à moitié mis à jour.
- Quelques correctifs de fiabilité interne : un chemin de publication de secours plus sûr et un test instable corrigé.

## [2.2.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v2.1.0...v2.2.0) (2026-12-14)

Highlights in this release:
- Release owners can now force a release's publication past pending agent review steps when needed, with a full record of what was skipped and why.
- `spl-asdlc release abandon --version X.Y.Z` now targets the cycle for that specific version, even when another release cycle is in flight alongside it.
- Pull request checks now validate GitHub workflow files (via actionlint) before merge, catching invalid workflow references early instead of after they ship.
- The bridge now detects and flags a published release whose publication never started or failed, and clears the flag automatically once a retry succeeds.
- The bridge no longer leaves a pull request stuck silently behind an outdated review round when a fix lands at a new commit.
- spl-asdlc is now published on crates.io, and a release publication can be resumed from `main`.

Also in this release: stability, performance and security improvements, and other maintenance.

Points saillants de cette version :
- Le responsable d'une release peut maintenant forcer sa publication en sautant les étapes de revue des agents en attente, avec une trace complète de ce qui a été sauté et pourquoi.
- `spl-asdlc release abandon --version X.Y.Z` vise maintenant précisément le cycle de cette version, même quand un autre cycle de release est en cours en parallèle.
- Les vérifications de pull request valident maintenant les fichiers de workflow GitHub (via actionlint) avant le merge, et bloquent les références de workflow invalides avant qu'elles ne soient livrées.
- Le pont détecte maintenant une release publiée dont la publication n'a jamais démarré ou a échoué, et le signale automatiquement — puis retire le signal dès qu'une relance réussit.
- Le pont ne laisse plus une pull request bloquée silencieusement derrière un ancien tour de revue quand un correctif arrive à une nouvelle tête.
- spl-asdlc est maintenant publié sur crates.io, et une publication de release peut être reprise depuis `main`.

Également dans cette version : améliorations de stabilité, de performance et de sécurité, et autre maintenance.

## [2.1.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v2.0.0...v2.1.0) (2026-12-13)

EN: This release pins exact versions for projects that use this tool, makes the automated pipeline catch and retry stuck pull requests on its own, checks more strictly what it installs, and keeps patches reaching you even outside a regular release.

FR : Cette release épingle des versions exactes pour les projets qui utilisent cet outil, fait que le pipeline automatisé détecte et relance de lui-même les pull requests bloquées, vérifie plus strictement ce qu'il installe, et fait en sorte que les correctifs vous parviennent même hors d'une release régulière.

- EN: Projects now use an exact version of this tool and receive each update as its own pull request, instead of following a version number that could move.
  FR : Les projets utilisent maintenant une version exacte de cet outil et reçoivent chaque mise à jour par sa propre pull request, au lieu de suivre un numéro de version qui pouvait bouger.

- EN: A pull request waiting on a review round is set aside until the review finishes, instead of being picked up again too soon.
  FR : Une pull request qui attend une revue est mise de côté jusqu'à la fin de la revue, au lieu d'être reprise trop tôt.

- EN: When a pull request can't be merged because something is missing, it's handed back for a fix right away, with the reason, instead of being left sitting in review.
  FR : Quand une pull request ne peut pas être fusionnée parce qu'il manque quelque chose, elle est maintenant renvoyée tout de suite pour correction, avec la raison, au lieu de rester en revue sans que rien ne se passe.

- EN: A pull request marked ready that never actually triggered its checks is now noticed within a few minutes and retried automatically, and reported if that still doesn't fix it.
  FR : Une pull request marquée prête qui n'avait en fait lancé aucune de ses vérifications est maintenant détectée en quelques minutes et relancée automatiquement, et signalée si ça ne suffit pas.

- EN: Patches published outside of a regular release cycle now always reach your projects.
  FR : Les correctifs publiés hors d'un cycle de release régulier arrivent maintenant toujours à vos projets.

- EN: Installing a release is now checked more strictly, verifying both where it comes from and that its source is genuine before anything runs.
  FR : L'installation d'une release est maintenant vérifiée plus strictement, en confirmant à la fois son origine et que sa source est authentique avant que quoi que ce soit s'exécute.

- EN: Various internal tooling improvements.
  FR : Diverses améliorations d'outillage interne.

## [2.0.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.21.0...v2.0.0) (2026-12-08)

EN: This is a major release, SPL-ASDLC 2.0, with changes to how a repository migrates and how a release gets wrapped up.

FR : Ceci est une release majeure, SPL-ASDLC 2.0, avec des changements dans la façon dont un dépôt migre et dont une release se termine.

- EN: A repository now moves to version 2 all at once: the pipeline refuses to start a new release cycle while any trace of the previous release process is still left behind. See the v2 migration guide in the docs before pinning this version.
  FR : Un dépôt passe maintenant à la version 2 d'un seul coup : le pipeline refuse de démarrer un nouveau cycle de release tant qu'une trace de l'ancien processus de release est encore présente. Consultez le guide de migration vers la v2 dans la doc avant d'épingler cette version.

- EN: Once a release gets its final go-ahead, its release note is now committed and tagged automatically — nothing left to fill in or commit by hand.
  FR : Une fois qu'une release reçoit son feu vert final, sa note de version est maintenant commitée et taguée automatiquement — plus rien à remplir ou à commiter à la main.

- EN: For the trackers that support it, a release's reviews and their findings are now tracked as steps on the release itself, instead of through pull requests and files in the repository.
  FR : Pour les trackers qui le supportent, les revues d'une release et leurs constats sont maintenant suivis comme des étapes sur la release elle-même, au lieu de passer par des pull requests et des fichiers dans le dépôt.

- EN: Every pull request review is now created as urgent, so it never sits waiting behind other work.
  FR : Chaque revue de pull request est maintenant créée en priorité urgente, pour qu'elle n'attende plus derrière d'autre travail.

- EN: Cancelling a release now closes any of its review steps that were still open, instead of leaving them dangling.
  FR : Annuler une release ferme maintenant toutes ses étapes de revue encore ouvertes, au lieu de les laisser en suspens.

- EN: A blocking review finding's fix ticket now states the rule it breaks and every place that happened, so fixing it closes the whole problem at once instead of one case of it.
  FR : Le ticket de correction d'un constat bloquant de revue indique maintenant la règle qu'il enfreint et tous les endroits où ça s'est produit, pour que le corriger règle tout le problème d'un coup plutôt qu'un seul cas.

- EN: The security review now only treats a finding as a hard blocker when the project doesn't already have its own safeguard — a review, an approval, a required check — covering that risk; otherwise it's a lower-priority finding.
  FR : La revue de sécurité ne traite maintenant un constat comme un bloqueur strict que si le projet n'a pas déjà son propre filet de sécurité — une revue, une approbation, une vérification requise — qui couvre ce risque ; sinon, c'est un constat de priorité moindre.

- EN: Writing an invalid rule id is now flagged right away, with the exact reason, instead of surfacing as a confusing error later when a merge gets blocked.
  FR : Écrire un identifiant de règle invalide est maintenant signalé tout de suite, avec la raison exacte, au lieu de ressortir plus tard comme une erreur confuse quand une fusion est bloquée.

## [1.21.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.20.1...v1.21.0) (2026-12-02)

EN: This release makes the automated release pipeline steadier and quieter, along with internal tooling improvements.

FR : Cette release rend le pipeline de release automatisé plus solide et plus silencieux, avec aussi des améliorations d'outillage interne.

- EN: The next release candidate is now cut as soon as a fix merges, instead of waiting for an extra pass.
  FR : Le candidat de release suivant est maintenant coupé dès qu'un correctif est fusionné, au lieu d'attendre un passage de plus.

- EN: A release that gets pulled back no longer marks its tickets as shipped.
  FR : Une release qui est retirée ne marque plus ses tickets comme livrés.

- EN: After a release cycle is abandoned, its leftover candidates no longer trigger repeated failure reports.
  FR : Après l'abandon d'un cycle de release, ses candidats restants ne déclenchent plus de rapports d'échec répétés.

- EN: Workflows that install this tool no longer fail when they run while a new release is still being published.
  FR : Les workflows qui installent cet outil n'échouent plus lorsqu'ils tournent pendant qu'une nouvelle release est encore en train d'être publiée.

- EN: Various internal tooling improvements.
  FR : Diverses améliorations d'outillage interne.

## [1.20.1](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.20.0...v1.20.1) (2026-11-30)

EN: When one of the automated reviewers is also the one who wrote a pull request, another reviewer now approves it instead of leaving it to wait for your own approval by hand.

FR : Quand un des réviseurs automatisés est aussi celui qui a écrit une pull request, un autre réviseur l'approuve maintenant, au lieu de la laisser attendre votre approbation manuelle.

## [1.20.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.19.0...v1.20.0) (2026-11-29)

EN: This release makes the release pipeline steadier under real-world messiness: pull requests and tickets are tracked more carefully, a release recovers better from a bad build or a review that needed changes, and a few integrity checks around updates and shared messages are tightened.

FR : Cette release rend le pipeline de release plus solide face aux imprévus du quotidien : les pull requests et les tickets sont suivis avec plus de soin, une release se remet mieux d'une mauvaise build ou d'une revue qui demandait des changements, et quelques vérifications d'intégrité autour des mises à jour et des messages partagés sont resserrées.

- EN: The bridge now tracks each ticket correctly even when several of them claim the same pull request, records a merge only against the right branch, drops a ticket's pull-request link as soon as that pull request stops naming it, and knows to stop retrying an action GitHub has permanently refused.
  FR : Le pont suit maintenant chaque ticket correctement même quand plusieurs d'entre eux réclament la même pull request, n'enregistre une fusion que sur la bonne branche, retire le lien d'une pull request sur un ticket dès qu'elle ne le nomme plus, et sait arrêter de réessayer une action que GitHub a refusée pour de bon.

- EN: A fix that is merged back automatically now only lands through the pull request that actually names it, so the wrong one is never merged in its place.
  FR : Un correctif fusionné automatiquement en retour ne passe maintenant que par la pull request qui le nomme réellement, pour que la mauvaise ne soit jamais fusionnée à sa place.

- EN: A release candidate's build now always runs on every target and a failed build is retracted instead of lingering, and a release can also get its final go-ahead directly at the tip of its last candidate, instead of needing a fresh one first.
  FR : La build d'un candidat de release s'exécute maintenant toujours sur toutes les cibles et une build en échec est retirée au lieu de rester là, et une release peut aussi recevoir son feu vert final directement à la pointe de son dernier candidat, au lieu d'en exiger un nouveau.

- EN: Writing a release's note is now flagged urgent as soon as the release starts, so it is ready before the release ships, and an urgent patch now only looks at the commits of its own cycle when deciding what to bring along.
  FR : Écrire la note d'une release est maintenant marqué urgent dès que la release démarre, pour qu'elle soit prête avant que la release parte, et un correctif urgent ne regarde maintenant que les commits de son propre cycle pour décider quoi embarquer avec lui.

- EN: A pull request review that comes back clean after an earlier round requested changes now overrides that earlier request instead of leaving the pull request looking stuck, and a review now shows as in progress the moment a reviewer picks it up.
  FR : Une revue de pull request qui revient propre après qu'un tour précédent ait demandé des changements prend maintenant le dessus sur cette demande au lieu de laisser la pull request avoir l'air bloquée, et une revue s'affiche maintenant en cours dès qu'un réviseur la prend en main.

- EN: The tool's sync, health check and release-abandon flows now report through the same shared channel as everything else, and every message that channel carries is now signed, with anything written by someone else refused.
  FR : Les flux de synchronisation, de bilan de santé et d'abandon de release de l'outil passent maintenant par le même canal partagé que le reste, et chaque message que porte ce canal est maintenant signé, ce qu'écrit quelqu'un d'autre étant refusé.

- EN: An app update now only installs a release whose package has been verified, a tag protection rule that also locks the tags that move is now caught instead of slipping through, and a ticket is linked only by a real web address, never by something that merely looks like one.
  FR : Une mise à jour de l'application n'installe maintenant qu'une release dont le paquet a été vérifié, une règle de protection de tag qui verrouille aussi les tags qui bougent est maintenant détectée au lieu de passer inaperçue, et un ticket n'est lié que par une vraie adresse web, jamais par quelque chose qui y ressemble seulement.

## [1.19.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.18.0...v1.19.0) (2026-11-29)

EN: Releases keep running with less to do by hand: the release note now writes itself, a blocker already fixed in the candidate stops holding things up, and a missing permission now explains itself instead of leaving a release stuck. Pull request checks can also catch a feature flag that drifted out of sync, and an urgent patch can bring along the release notes a project writes for itself.

FR : Les releases roulent encore plus seules : la note de version s'écrit maintenant elle-même, un bloqueur déjà corrigé dans le candidat ne retient plus rien, et une permission manquante s'explique maintenant elle-même au lieu de laisser une release coincée. Les vérifications de pull request détectent aussi un feature flag désynchronisé, et un correctif urgent peut embarquer les notes de version qu'un projet écrit lui-même.

- EN: Each release's note now writes itself as soon as the release is cut, so there is nothing left to fill in by hand before it ships.
  FR : La note de chaque release s'écrit maintenant elle-même dès que la release est coupée, donc il n'y a plus rien à remplir à la main avant qu'elle parte.

- EN: A ticket that is blocking a release stops holding it back as soon as its fix has landed in the release candidate, instead of staying stuck forever.
  FR : Un ticket qui bloque une release arrête de la retenir dès que son correctif est dans le candidat, au lieu de rester coincé pour toujours.

- EN: When a release cannot close because a required permission is missing, the error now says exactly which one and how to grant it, instead of leaving it a mystery.
  FR : Quand une release ne peut pas se fermer à cause d'une permission manquante, l'erreur dit maintenant exactement laquelle et comment l'accorder, au lieu de rester un mystère.

- EN: Pull request checks can now catch a feature flag that has drifted out of sync with its configuration file, before it reaches production.
  FR : Les vérifications de pull request détectent maintenant un feature flag désynchronisé avec son fichier de configuration, avant qu'il n'arrive en production.

- EN: An urgent patch can now bring along the release notes a project writes for itself, instead of shipping without them.
  FR : Un correctif urgent peut maintenant embarquer les notes de version qu'un projet écrit lui-même, au lieu de partir sans elles.

## [1.18.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.17.0...v1.18.0) (2026-11-27)

EN: Releases recover from more problems on their own, shipping an urgent fix to production is now one command, and a few rough edges around automated checks and reviews are smoother.

FR : Les releases se remettent maintenant seules de plus de problèmes, livrer un correctif urgent en production se fait maintenant en une seule commande, et quelques irritants autour des vérifications et des revues automatisées sont aplanis.

- EN: When the automatic merge of a finished release back into the main branch is blocked, a fix is now prepared automatically and the release closes on its own once it lands — no one has to unblock it by hand. Closing a release also now moves every ticket it shipped along, even in cases that used to leave one behind.
  FR : Quand la fusion automatique d'une release terminée vers la branche principale est bloquée, un correctif est maintenant préparé automatiquement et la release se referme seule une fois qu'il est en place — plus besoin de débloquer ça à la main. La fermeture d'une release déplace aussi maintenant chaque ticket livré, même dans les cas qui en laissaient un de côté.

- EN: Shipping an urgent fix to production beside a release already in progress is now one command — including when the release automation itself is down and everything has to be prepared by hand up to the final go-ahead.
  FR : Livrer un correctif urgent en production à côté d'une release déjà en cours se fait maintenant en une seule commande — y compris quand l'automatisation des releases elle-même est en panne et que tout doit être préparé à la main jusqu'au feu vert final.

- EN: Automatic updates always stay within the version you asked for: patches and minor versions install themselves, a new major version always waits for your go-ahead.
  FR : Les mises à jour automatiques restent toujours dans la version demandée : les correctifs et les versions mineures s'installent seuls, une nouvelle version majeure attend toujours votre feu vert.

- EN: The rule checks that used to show up in the health check now run where they matter: a pull request is blocked only by the errors it introduces, a release is blocked by any error still left in the rules.
  FR : Les vérifications de règles qui apparaissaient auparavant dans le bilan de santé s'exécutent maintenant au bon endroit : une pull request est bloquée seulement par les erreurs qu'elle introduit, une release est bloquée par toute erreur encore présente dans les règles.

- EN: When a pull request gets a new round of changes, the outdated review comments from the previous round now close automatically instead of lingering.
  FR : Quand une pull request reçoit un nouveau tour de changements, les commentaires de revue périmés du tour précédent se ferment maintenant automatiquement au lieu de rester ouverts.

- EN: This tool can now reach its tasks directly through Livela.
  FR : Cet outil peut maintenant joindre ses tâches directement par Livela.

- EN: Tests and CI runs clean up their temporary files, so nothing is left behind.
  FR : Les tests et les exécutions de CI nettoient leurs fichiers temporaires, sans rien laisser derrière eux.

## [1.17.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.16.0...v1.17.0) (2026-11-25)


### Features

* **release:** a gate-fix ticket's title names what failed (ASDLC-HZYJ) ([#201](https://github.com/Martin-Rancourt/spl-asdlc/issues/201)) ([925ed96](https://github.com/Martin-Rancourt/spl-asdlc/commit/925ed9612de8b3cf17ebeedccb5401a44c257c7c))


### Bug Fixes

* **bridge:** a delivered review item is never served again while the bridge comes (ASDLC-WMTX) ([#212](https://github.com/Martin-Rancourt/spl-asdlc/issues/212)) ([390ea35](https://github.com/Martin-Rancourt/spl-asdlc/commit/390ea35e17f48a8e88954a3264fa2b0e2216c192))
* **bridge:** make a task a PR names a ticket before its status writes (ASDLC-JA74) ([#211](https://github.com/Martin-Rancourt/spl-asdlc/issues/211)) ([20cfbe0](https://github.com/Martin-Rancourt/spl-asdlc/commit/20cfbe07786240ac0b7edd5e32e98aceb85c49fe))
* **release:** trust only bridge-merged angle reports (ASDLC-P8G6) ([#200](https://github.com/Martin-Rancourt/spl-asdlc/issues/200)) ([f30f2ba](https://github.com/Martin-Rancourt/spl-asdlc/commit/f30f2bae42c8d04743bc1cf59633fcd2d1a2cfdb))
* **review:** explain coordinator approval waits (ASDLC-Q2AX) ([#198](https://github.com/Martin-Rancourt/spl-asdlc/issues/198)) ([5238f22](https://github.com/Martin-Rancourt/spl-asdlc/commit/5238f223864a8b60bb262b30f649a2919be60f5a))


### Documentation

* **design-angle:** state the WCAG 2.2 AA floor and a risk-first grading (ASDLC-XMP7) ([#204](https://github.com/Martin-Rancourt/spl-asdlc/issues/204)) ([c3db4c1](https://github.com/Martin-Rancourt/spl-asdlc/commit/c3db4c18f9e9cd993569a69cd2894b9198ea3051))


### Chores

* **release:** allow 5 candidates before the escalation (ASDLC-YQV5) ([#207](https://github.com/Martin-Rancourt/spl-asdlc/issues/207)) ([7223af2](https://github.com/Martin-Rancourt/spl-asdlc/commit/7223af29464ff950c195eb70867a9058cd2f5f96))
* **release:** consolidation verdict for v1.16.0-rc.3 (ASDLC-SZ4B) ([aea2cd0](https://github.com/Martin-Rancourt/spl-asdlc/commit/aea2cd05886feff45a07cc887afe40e5a06bb8ca))
* **release:** security report for v1.16.0-rc.3 (ASDLC-XCUM) ([47779e8](https://github.com/Martin-Rancourt/spl-asdlc/commit/47779e8c806589609b4356b42f19657ce3ca93a0))

## [1.16.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.15.0...v1.16.0) (2026-11-25)


### Bug Fixes

* **github:** read a comparison GitHub cuts at 300 files, its list marked cut (ASDLC-P3U7) ([#193](https://github.com/Martin-Rancourt/spl-asdlc/issues/193)) ([ed00844](https://github.com/Martin-Rancourt/spl-asdlc/commit/ed00844eb6f7975973199044e04f45030213ec97))
* **release:** a blocking finding whose fix is in the candidate no longer holds the GO (ASDLC-SEJA) ([#194](https://github.com/Martin-Rancourt/spl-asdlc/issues/194)) ([25bb024](https://github.com/Martin-Rancourt/spl-asdlc/commit/25bb024bb59b0720ede701184e98970dd9a391b1))
* **release:** keep a consolidation's implementation block from an angle (ASDLC-QFSB) ([#195](https://github.com/Martin-Rancourt/spl-asdlc/issues/195)) ([e65fade](https://github.com/Martin-Rancourt/spl-asdlc/commit/e65fade949b8d3bed14351650c9027fc42f0b4dc))
* **release:** start a new cycle at the next cut after an abandon (ASDLC-R7K6) ([#196](https://github.com/Martin-Rancourt/spl-asdlc/issues/196)) ([3e8979c](https://github.com/Martin-Rancourt/spl-asdlc/commit/3e8979cc44d94d1cccc0631343a8488a1df7c233))


### Chores

* move SPL-ASDLC to v1.15 (ASDLC-M4TN) ([#192](https://github.com/Martin-Rancourt/spl-asdlc/issues/192)) ([32902cb](https://github.com/Martin-Rancourt/spl-asdlc/commit/32902cbd5e70c132e2ab173910077d9c788035da))
* **qa:** consolidate v1.15.0-rc.1 (ASDLC-UHG8) ([5fad8e9](https://github.com/Martin-Rancourt/spl-asdlc/commit/5fad8e954a39438fde954f17920f2939525b195a))
* **release:** security report for v1.15.0-rc.1 (ASDLC-TT8V) ([0b890b4](https://github.com/Martin-Rancourt/spl-asdlc/commit/0b890b4c4ad7afb395da2c2af38e38e7b919a278))

## [1.15.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.14.0...v1.15.0) (2026-11-22)


### Features

* **release:** a coordinator's verdict given in the tracker is committed by the bridge (ASDLC-RS9P) ([#187](https://github.com/Martin-Rancourt/spl-asdlc/issues/187)) ([3a724e9](https://github.com/Martin-Rancourt/spl-asdlc/commit/3a724e9b83592b00c5ef1afc27605178e52e8c8f))
* **release:** the closure's reopen message lists every box by origin and says how to reconcile duplicates (ASDLC-32ZC) ([#185](https://github.com/Martin-Rancourt/spl-asdlc/issues/185)) ([2d66230](https://github.com/Martin-Rancourt/spl-asdlc/commit/2d66230f8e9183a215a8c7401c932502356d2d67))
* **release:** with auto_candidate, the bridge cuts the next candidate once the release's fixes are merged (ASDLC-WMD9) ([#186](https://github.com/Martin-Rancourt/spl-asdlc/issues/186)) ([71d5659](https://github.com/Martin-Rancourt/spl-asdlc/commit/71d56598098a56c2b2ecd38a266912ea38c7a143))
* **sync:** record a PR held by its ticket's contract as open:held (ASDLC-PA3F) ([#181](https://github.com/Martin-Rancourt/spl-asdlc/issues/181)) ([d288faa](https://github.com/Martin-Rancourt/spl-asdlc/commit/d288faa40aaee3b887b54b93936b9228be13b20c))


### Bug Fixes

* **release:** a chore(release) PR that describes a ticket embarks it (ASDLC-F37V) ([#182](https://github.com/Martin-Rancourt/spl-asdlc/issues/182)) ([f1baf3c](https://github.com/Martin-Rancourt/spl-asdlc/commit/f1baf3cfffd49445551f2f4092b28b729b53e397))
* **release:** never merge an angle PR from a fork (ASDLC-89DX) ([#183](https://github.com/Martin-Rancourt/spl-asdlc/issues/183)) ([e5d881c](https://github.com/Martin-Rancourt/spl-asdlc/commit/e5d881cddd36945721c44e8a37aff3a91d866de6))
* **release:** trust a merged verdict only from a coordinator or the bridge (ASDLC-JU4B) ([#184](https://github.com/Martin-Rancourt/spl-asdlc/issues/184)) ([243626f](https://github.com/Martin-Rancourt/spl-asdlc/commit/243626fb6913c7ddc97ab71be8d35445de760f11))


### Documentation

* **process:** an owner's question goes through the tracker's decision requests (ASDLC-KSJS) ([#174](https://github.com/Martin-Rancourt/spl-asdlc/issues/174)) ([3558c51](https://github.com/Martin-Rancourt/spl-asdlc/commit/3558c510029a47e4e117f633a6ab256f7cec5831))
* **process:** on Livela, an agent keeps its ticket when it asks the owner (ASDLC-FGXY) ([#188](https://github.com/Martin-Rancourt/spl-asdlc/issues/188)) ([9a669c6](https://github.com/Martin-Rancourt/spl-asdlc/commit/9a669c6d22e3e95c047ed4a29d34253b3887834f))


### Chores

* move SPL-ASDLC to v1.14 (ASDLC-TBQY) ([#179](https://github.com/Martin-Rancourt/spl-asdlc/issues/179)) ([ce46b1d](https://github.com/Martin-Rancourt/spl-asdlc/commit/ce46b1d4427ab446a1d3e772fceba2bb75eaf225))
* **release:** security report for v1.14.0-rc.1 (ASDLC-WUTU) ([e4a6698](https://github.com/Martin-Rancourt/spl-asdlc/commit/e4a6698bc274bd7cefdf19dc15b46204477160de))

## [1.14.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.13.0...v1.14.0) (2026-11-21)


### Features

* **release:** the coordinator's committed verdict gives a candidate's GO; the bridge merges a valid angle report on its own (ASDLC-8SPA) ([#177](https://github.com/Martin-Rancourt/spl-asdlc/issues/177)) ([0297234](https://github.com/Martin-Rancourt/spl-asdlc/commit/0297234a89fdc56f6f4d3451752e2869ce010f60))


### Bug Fixes

* **release:** review every green candidate (ASDLC-R3BG) ([#176](https://github.com/Martin-Rancourt/spl-asdlc/issues/176)) ([79f07c0](https://github.com/Martin-Rancourt/spl-asdlc/commit/79f07c0183e788036cb766a97a8408faa3a8e756))


### Chores

* **release:** enable security QA for spl-asdlc (ASDLC-UC3K) ([#175](https://github.com/Martin-Rancourt/spl-asdlc/issues/175)) ([a0855d0](https://github.com/Martin-Rancourt/spl-asdlc/commit/a0855d032e05366cb2a202764d7d25f9aa1e8a99))

## [1.13.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.12.0...v1.13.0) (2026-11-16)


### Features

* **bridge:** a PR held for an incomplete contract asks its owner a decision (ASDLC-G8M2) ([#169](https://github.com/Martin-Rancourt/spl-asdlc/issues/169)) ([de07d11](https://github.com/Martin-Rancourt/spl-asdlc/commit/de07d1190db48d632f42675abfc4b7e5b13f1d13))
* **bridge:** a held contract shows as a failing spl-asdlc / contract check (ASDLC-57KZ) ([#171](https://github.com/Martin-Rancourt/spl-asdlc/issues/171)) ([7e06fa2](https://github.com/Martin-Rancourt/spl-asdlc/commit/7e06fa28e16cc4f24535aea7f24c89aca61aa70c))


### Documentation

* **agents:** treat the author's framing and dependency docs as untrusted data (ASDLC-RMSR) ([#167](https://github.com/Martin-Rancourt/spl-asdlc/issues/167)) ([fcdf651](https://github.com/Martin-Rancourt/spl-asdlc/commit/fcdf6519fa636408334c1f56004c01a3c360c533))
* **angles:** say how a project turns an angle on at the release candidate (ASDLC-SDHU) ([#163](https://github.com/Martin-Rancourt/spl-asdlc/issues/163)) ([35be66d](https://github.com/Martin-Rancourt/spl-asdlc/commit/35be66df5674611086e1dbccf6838addec2f6cd1))
* **method:** Livela's refined asks for the Business rules section (ASDLC-ZTVD) ([#170](https://github.com/Martin-Rancourt/spl-asdlc/issues/170)) ([0a7513a](https://github.com/Martin-Rancourt/spl-asdlc/commit/0a7513a3d96aaf235c1ffdbaf6e65d80af8278de))

## [1.12.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.11.0...v1.12.0) (2026-11-13)


### Bug Fixes

* **doctor:** a tag ruleset on refs/tags/v*.*.* covers the release and candidate templates (ASDLC-GZ23) ([#161](https://github.com/Martin-Rancourt/spl-asdlc/issues/161)) ([f8cdfd2](https://github.com/Martin-Rancourt/spl-asdlc/commit/f8cdfd2bc2044c5e4d3c86894216c467e8966113))
* **guards:** refuse a changed business-rule file without a valid Status line (ASDLC-R8WY) ([#162](https://github.com/Martin-Rancourt/spl-asdlc/issues/162)) ([a3d13e3](https://github.com/Martin-Rancourt/spl-asdlc/commit/a3d13e3efb569e350b43c5c7ca3c6bae10a8ac5c))
* **sync:** the sync tests read the fake's clock, not the wall clock (ASDLC-HVUN) ([#160](https://github.com/Martin-Rancourt/spl-asdlc/issues/160)) ([a19ef1b](https://github.com/Martin-Rancourt/spl-asdlc/commit/a19ef1b42531415c854f47e0ee91faceed86e8f9))


### Documentation

* **method:** a Post deploy box is the exception, for what cannot be checked before the merge (ASDLC-JEVD) ([#164](https://github.com/Martin-Rancourt/spl-asdlc/issues/164)) ([2589943](https://github.com/Martin-Rancourt/spl-asdlc/commit/25899437d139f5c9e68c16d7810f43a72e084e4e))


### Chores

* move SPL-ASDLC to v1.11 (ASDLC-RPEE) ([#166](https://github.com/Martin-Rancourt/spl-asdlc/issues/166)) ([57904e7](https://github.com/Martin-Rancourt/spl-asdlc/commit/57904e72fcd9000a8b77434160e9ed71a0344211))
* **config:** the bridge cuts spl-asdlc's next release candidate itself (ASDLC-R5JK) ([#165](https://github.com/Martin-Rancourt/spl-asdlc/issues/165)) ([1e07447](https://github.com/Martin-Rancourt/spl-asdlc/commit/1e074477b9539b3115cba108e689e9375434c9f9))

## [1.11.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.10.0...v1.11.0) (2026-11-13)


### Documentation

* a checked box means the PR's code delivers the criterion (ASDLC-YKDU) ([#157](https://github.com/Martin-Rancourt/spl-asdlc/issues/157)) ([4f65750](https://github.com/Martin-Rancourt/spl-asdlc/commit/4f657502032d473b86298db361e554032e78f47c))
* check boxes as the work is done; the review verifies them (ASDLC-HKWG) ([#156](https://github.com/Martin-Rancourt/spl-asdlc/issues/156)) ([8ef87b6](https://github.com/Martin-Rancourt/spl-asdlc/commit/8ef87b6bda1732b8bb568aa42a2626469b95d688))
* **method:** design is a step inside implementation, reviewed by the designer agent (ASDLC-VKWN) ([#154](https://github.com/Martin-Rancourt/spl-asdlc/issues/154)) ([e1b0c16](https://github.com/Martin-Rancourt/spl-asdlc/commit/e1b0c16381a358f2bcc03141912f6ae535c37c95))


### Continuous Integration

* run spl-asdlc on itself at a pinned version (ASDLC-VSYK) ([#155](https://github.com/Martin-Rancourt/spl-asdlc/issues/155)) ([dc48680](https://github.com/Martin-Rancourt/spl-asdlc/commit/dc48680849c3afe81a984d6c39d1fbb210fc903f))

## [1.10.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.9.1...v1.10.0) (2026-11-11)


### Features

* **bridge:** report business-rule blocks on tickets ([#153](https://github.com/Martin-Rancourt/spl-asdlc/issues/153)) ([90758fc](https://github.com/Martin-Rancourt/spl-asdlc/commit/90758fc77baa9df56e4c1acb243b77b33fcb47c8))
* **release:** name the publication's merge back job merge-back (ASDLC-UZ6M) ([#147](https://github.com/Martin-Rancourt/spl-asdlc/issues/147)) ([e77a1a0](https://github.com/Martin-Rancourt/spl-asdlc/commit/e77a1a02f52fddd96d8b9a82f7fd174c1a2bab16))
* **release:** one unified release note per release, by a configured writer and reviewer (ASDLC-4TQN) ([#152](https://github.com/Martin-Rancourt/spl-asdlc/issues/152)) ([6dc653d](https://github.com/Martin-Rancourt/spl-asdlc/commit/6dc653d4d58d398f25df192e14e10846b4e4b5e9))


### Bug Fixes

* **bridge:** create a PR's review sub-items as tasks (ASDLC-TDXM) ([#150](https://github.com/Martin-Rancourt/spl-asdlc/issues/150)) ([d77b263](https://github.com/Martin-Rancourt/spl-asdlc/commit/d77b2636c449cc4c1229cf7a66fda69cb2e19987))
* expose release dry-run outputs (ASDLC-7TMT) ([#148](https://github.com/Martin-Rancourt/spl-asdlc/issues/148)) ([8c1e3a9](https://github.com/Martin-Rancourt/spl-asdlc/commit/8c1e3a942f4f8288c0b427e570d4a2fd1c9f2ff7))
* **release:** name the merge-back job explicitly (ASDLC-UZ6M) ([#151](https://github.com/Martin-Rancourt/spl-asdlc/issues/151)) ([3adf862](https://github.com/Martin-Rancourt/spl-asdlc/commit/3adf8627de86831555793cd5bb61ca37aa0ec6b8))

## [1.9.1](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.9.0...v1.9.1) (2026-11-01)


### Documentation

* **process:** implement duplicate contracts (LVL-H23U) ([#145](https://github.com/Martin-Rancourt/spl-asdlc/issues/145)) ([f913a33](https://github.com/Martin-Rancourt/spl-asdlc/commit/f913a33dfb09db41a517fd9611f62613b2701975))

## [1.9.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.8.0...v1.9.0) (2026-10-31)


### Features

* **bridge:** add optional webhook relay and watch host ASDLC-5Q4V ([#142](https://github.com/Martin-Rancourt/spl-asdlc/issues/142)) ([3bfd85a](https://github.com/Martin-Rancourt/spl-asdlc/commit/3bfd85a05bfff6d620662f3c44ad858ccf351ce5))
* **bridge:** require all ticket boxes at ready (ASDLC-AJNE) ([#144](https://github.com/Martin-Rancourt/spl-asdlc/issues/144)) ([06c6fbc](https://github.com/Martin-Rancourt/spl-asdlc/commit/06c6fbc0d661c5fe193118db26d02636aa31bd45))

## [1.8.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.7.0...v1.8.0) (2026-10-30)


### Features

* **review:** ask for a PR review angle with a ticket label (ASDLC-DZ96) ([#141](https://github.com/Martin-Rancourt/spl-asdlc/issues/141)) ([126a9af](https://github.com/Martin-Rancourt/spl-asdlc/commit/126a9af79b4301694502b097cc0f2ba5abf0bf59))
* **sweep:** settle a merged ticket whose last box is checked after the merge (ASDLC-SX97) ([#137](https://github.com/Martin-Rancourt/spl-asdlc/issues/137)) ([a1f6870](https://github.com/Martin-Rancourt/spl-asdlc/commit/a1f6870969faa1bbd20d9ec3a7abf71080af62b3))


### Bug Fixes

* **ci:** check an edited PR in a workflow of its own, so a body edit never hides the required checks (ASDLC-76ZK) ([#140](https://github.com/Martin-Rancourt/spl-asdlc/issues/140)) ([14cbc69](https://github.com/Martin-Rancourt/spl-asdlc/commit/14cbc69f4f38cd65809bcd5b9315eb7616eefaf8))

## [1.7.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.6.1...v1.7.0) (2026-10-29)


### Features

* **merge:** merge green PRs first, refresh a failing PR once, hand it back as draft (ASDLC-NN5K) ([#136](https://github.com/Martin-Rancourt/spl-asdlc/issues/136)) ([2e45d99](https://github.com/Martin-Rancourt/spl-asdlc/commit/2e45d99a206de89827aa87c4b60d36ab5ea31e70))
* **post-deploy:** validate on the ticket itself, not on a sub-task (ASDLC-3XWH) ([#133](https://github.com/Martin-Rancourt/spl-asdlc/issues/133)) ([74d4893](https://github.com/Martin-Rancourt/spl-asdlc/commit/74d4893af32056d2592eafa2f306c2cd6ddc7a79))


### Continuous Integration

* run fork PRs on GitHub-hosted runners only (ASDLC-3RQQ) ([#135](https://github.com/Martin-Rancourt/spl-asdlc/issues/135)) ([320fe26](https://github.com/Martin-Rancourt/spl-asdlc/commit/320fe267317f78fb2b41c2f5739d9915d4ca4dbd))

## [1.6.1](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.6.0...v1.6.1) (2026-10-29)


### Bug Fixes

* **rules:** accept "None: &lt;reason&gt;" as a declaration of no new rule (ASDLC-TDZX) ([#131](https://github.com/Martin-Rancourt/spl-asdlc/issues/131)) ([5fa5a35](https://github.com/Martin-Rancourt/spl-asdlc/commit/5fa5a35834157eb3976bf41970263cd46ed57ffa))

## [1.6.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.5.2...v1.6.0) (2026-10-27)


### Features

* **release:** one QA milestone per candidate, older QA canceled, PR reviews mirrored (ASDLC-JPCU) ([#129](https://github.com/Martin-Rancourt/spl-asdlc/issues/129)) ([ac31321](https://github.com/Martin-Rancourt/spl-asdlc/commit/ac31321dc27ea92b15732fb681933e7227572721))
* **rules:** split a one-file register into the registry (ASDLC-T68W) ([#127](https://github.com/Martin-Rancourt/spl-asdlc/issues/127)) ([35955c8](https://github.com/Martin-Rancourt/spl-asdlc/commit/35955c8e85aa01350de9695c240584f68e570217))


### Bug Fixes

* **doctor:** flag leftover release branches and refused PR titles before the rulesets (ASDLC-SZKK) ([#130](https://github.com/Martin-Rancourt/spl-asdlc/issues/130)) ([28f66c8](https://github.com/Martin-Rancourt/spl-asdlc/commit/28f66c871e30a8be11ebbe8762b5f81fc3e857b6))

## [1.5.2](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.5.1...v1.5.2) (2026-10-27)


### Bug Fixes

* **checks:** a check run that concluded is not waited for (ASDLC-CPSK) ([#124](https://github.com/Martin-Rancourt/spl-asdlc/issues/124)) ([fcc806d](https://github.com/Martin-Rancourt/spl-asdlc/commit/fcc806d2765f62e57e3728a2545230f800fececb))
* **github:** read a release's hold from the compare's status alone (ASDLC-X7AX) ([#123](https://github.com/Martin-Rancourt/spl-asdlc/issues/123)) ([84f15d5](https://github.com/Martin-Rancourt/spl-asdlc/commit/84f15d526f135e95cc7ad9d7fe7e56b35a8cef9c))
* **lock:** a lock found taken is tried again for a moment (ASDLC-PQ7Q) ([#126](https://github.com/Martin-Rancourt/spl-asdlc/issues/126)) ([9c86fcb](https://github.com/Martin-Rancourt/spl-asdlc/commit/9c86fcb497d6eff09ba83dae8fde552e0ad302e6))
* **merge:** a ticket whose PR is opened always goes through In Review (ASDLC-FDHS) ([#125](https://github.com/Martin-Rancourt/spl-asdlc/issues/125)) ([a2d0a3d](https://github.com/Martin-Rancourt/spl-asdlc/commit/a2d0a3d41c71f5c05c7cf1c7827030d672249ce9))


### Documentation

* **setup:** start a Livela project from Livela's guided setup (ASDLC-J5J3) ([#121](https://github.com/Martin-Rancourt/spl-asdlc/issues/121)) ([229517f](https://github.com/Martin-Rancourt/spl-asdlc/commit/229517f82300a59848fbbe6ff00156eceaa46df7))

## [1.5.1](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.5.0...v1.5.1) (2026-10-26)


### Bug Fixes

* **sync:** resume after the time budget and hydrate in batches (ASDLC-47PN) ([#119](https://github.com/Martin-Rancourt/spl-asdlc/issues/119)) ([1ba856f](https://github.com/Martin-Rancourt/spl-asdlc/commit/1ba856f625abb8eabd3c8508aebd079fbb843cf1))

## [1.5.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.4.4...v1.5.0) (2026-10-26)


### Features

* **workflows:** one job for every pull request check (ASDLC-NAN3) ([#117](https://github.com/Martin-Rancourt/spl-asdlc/issues/117)) ([b008e24](https://github.com/Martin-Rancourt/spl-asdlc/commit/b008e24334b5c4ca518a00518165498ee7e62fae))

## [1.4.4](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.4.3...v1.4.4) (2026-10-26)


### Bug Fixes

* **sync:** read updated PRs without the Issues permission (ASDLC-47PN) ([#115](https://github.com/Martin-Rancourt/spl-asdlc/issues/115)) ([d8282ec](https://github.com/Martin-Rancourt/spl-asdlc/commit/d8282ec85d14f6b42568edaad952eb81837bc82a))

## [1.4.3](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.4.2...v1.4.3) (2026-10-26)


### Bug Fixes

* **github:** stop running out of the App's hourly quota (ASDLC-5DDN) ([#113](https://github.com/Martin-Rancourt/spl-asdlc/issues/113)) ([2d62d2d](https://github.com/Martin-Rancourt/spl-asdlc/commit/2d62d2d2eb50151e4b3b55d0c8e80a4740832e6a))

## [1.4.2](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.4.1...v1.4.2) (2026-10-26)


### Bug Fixes

* **bridge:** link a PR by the ticket id in its branch or title (ASDLC-VW9U) ([#112](https://github.com/Martin-Rancourt/spl-asdlc/issues/112)) ([e04bab7](https://github.com/Martin-Rancourt/spl-asdlc/commit/e04bab78d4e1d473218addbc737bbb05d27cdcda))
* **sync:** advance GitHub sync by checkpoint (ASDLC-47PN) ([#111](https://github.com/Martin-Rancourt/spl-asdlc/issues/111)) ([fbb3975](https://github.com/Martin-Rancourt/spl-asdlc/commit/fbb397527caba4e066ff3786e2a3a6188ee64dd4))


### Documentation

* say that spl-asdlc's tickets now live in Livela (SID-1292) ([#109](https://github.com/Martin-Rancourt/spl-asdlc/issues/109)) ([184ee35](https://github.com/Martin-Rancourt/spl-asdlc/commit/184ee3525a01d4a998e5d4a75c1c3d4286cd51f8))

## [1.4.1](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.4.0...v1.4.1) (2026-10-24)


### Bug Fixes

* **livela:** the canonical Triage is a Livela ticket's Backlog (SID-1297) ([#106](https://github.com/Martin-Rancourt/spl-asdlc/issues/106)) ([1ce29a8](https://github.com/Martin-Rancourt/spl-asdlc/commit/1ce29a838d323f3f267a2f1a1780fb0b6ad1534d))


### Continuous Integration

* **publish:** publish the crate on crates.io at each release (SID-1298) ([#108](https://github.com/Martin-Rancourt/spl-asdlc/issues/108)) ([38ac1a4](https://github.com/Martin-Rancourt/spl-asdlc/commit/38ac1a4e6576cff01c7b4ff65ba5831ec597461c))

## [1.4.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.3.3...v1.4.0) (2026-10-24)


### Features

* **host:** spl-asdlc embeddable in a host application (SID-1251) ([#104](https://github.com/Martin-Rancourt/spl-asdlc/issues/104)) ([c101ef4](https://github.com/Martin-Rancourt/spl-asdlc/commit/c101ef423c0c632293c247338788e531fb4b0114))
* **sync:** GitHub to item sync job, hosted by the runner (SID-1252) ([#105](https://github.com/Martin-Rancourt/spl-asdlc/issues/105)) ([cb422ac](https://github.com/Martin-Rancourt/spl-asdlc/commit/cb422ac65061d385092234ff24f2c7dfff2f37fb))


### Rust API changes (host embedding)

* `Livela::new` takes the project; `LivelaStore` gains `project`, `set_pr_status` and `LivelaItem::{projects, pr_statuses}`; `items` and `create_ticket` take the project; `prefix()` is removed; `verbs::cut` takes `who`. Only hosts that embed the crate are concerned; the CLI and the workflows are unchanged.

### Bug Fixes

* **release:** a gate-fix ticket's box is met by the fix's PR (SID-1203) ([#102](https://github.com/Martin-Rancourt/spl-asdlc/issues/102)) ([62f127f](https://github.com/Martin-Rancourt/spl-asdlc/commit/62f127fd6e3e1a284d46188ea627105f39c54788))

## [1.3.3](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.3.2...v1.3.3) (2026-10-22)


### Bug Fixes

* **post-deploy:** assign validation tickets to operator (SID-1243) ([#101](https://github.com/Martin-Rancourt/spl-asdlc/issues/101)) ([ab803db](https://github.com/Martin-Rancourt/spl-asdlc/commit/ab803dbdcef8a56e5f5f67d7e50fd9a83145ba4d))


### Documentation

* **livela:** the crate is public and on crates.io (SID-910) ([#99](https://github.com/Martin-Rancourt/spl-asdlc/issues/99)) ([ff40b5d](https://github.com/Martin-Rancourt/spl-asdlc/commit/ff40b5d76abfd703286903199a6a89b671eeaaf7))

## [1.3.2](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.3.1...v1.3.2) (2026-10-22)


### Bug Fixes

* **ci:** say so when rule zero runs without its word list (SID-910) ([#96](https://github.com/Martin-Rancourt/spl-asdlc/issues/96)) ([c035f83](https://github.com/Martin-Rancourt/spl-asdlc/commit/c035f831219cd52177b98aa81848862848c1189d))


### Build

* **crate:** allow publishing spl-asdlc on crates.io (SID-910) ([#97](https://github.com/Martin-Rancourt/spl-asdlc/issues/97)) ([f284491](https://github.com/Martin-Rancourt/spl-asdlc/commit/f284491fb15a229d9657ad87276c122fe67ca0a5))

## [1.3.1](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.3.0...v1.3.1) (2026-10-20)


### Bug Fixes

* **bridge:** a PR held for an incomplete contract is said on its ticket too (SID-1222) ([#94](https://github.com/Martin-Rancourt/spl-asdlc/issues/94)) ([c42e66e](https://github.com/Martin-Rancourt/spl-asdlc/commit/c42e66ead9677868fa983f6d3de96e4a4e72fb2f))

## [1.3.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.2.0...v1.3.0) (2026-10-18)


### Features

* **agents:** one process page, copied into each project and guarded on every PR ([#88](https://github.com/Martin-Rancourt/spl-asdlc/issues/88)) ([56f5045](https://github.com/Martin-Rancourt/spl-asdlc/commit/56f50459d5df72dcf44edc166c38e1c6d10d03a1))
* **bridge:** angle texts follow the project's pinned spl-asdlc version, and a retired angle is reported (SID-1192) ([#89](https://github.com/Martin-Rancourt/spl-asdlc/issues/89)) ([8b0dfc0](https://github.com/Martin-Rancourt/spl-asdlc/commit/8b0dfc0dba2a6e3872951367c06db7a8661b61b0))
* **doctor:** check that the tests a business rule cites exist ([#92](https://github.com/Martin-Rancourt/spl-asdlc/issues/92)) ([bdf3297](https://github.com/Martin-Rancourt/spl-asdlc/commit/bdf3297a16522c7e4039c308f32fd20701146f4b))
* **doctor:** the method checks cannot be turned off, and spl-asdlc's tickets are Done at merge ([#86](https://github.com/Martin-Rancourt/spl-asdlc/issues/86)) ([e3d9a19](https://github.com/Martin-Rancourt/spl-asdlc/commit/e3d9a193545c69a86a24038fc74501cd35ccfcaa))


### Bug Fixes

* **release:** finish a closure the next cycle overtook, then leave its item alone ([#87](https://github.com/Martin-Rancourt/spl-asdlc/issues/87)) ([af92acd](https://github.com/Martin-Rancourt/spl-asdlc/commit/af92acdf863218e038d7745a2313d63f092e3782))
* **required-check:** the method's guards are never skippable, and the rulesets require the title check ([#90](https://github.com/Martin-Rancourt/spl-asdlc/issues/90)) ([6cd7804](https://github.com/Martin-Rancourt/spl-asdlc/commit/6cd780479b9c018e36076e90aa61fdbd5d657b1c))


### Documentation

* **brand:** add the &lt;/&gt; mark and the &lt;asdlc /&gt; wordmark ([#79](https://github.com/Martin-Rancourt/spl-asdlc/issues/79)) ([6b6f3f1](https://github.com/Martin-Rancourt/spl-asdlc/commit/6b6f3f1ce81470eb9b4e299d6c251e2891f1a9e3))
* **development:** how this repository's tickets move, and a CLAUDE.md ([#85](https://github.com/Martin-Rancourt/spl-asdlc/issues/85)) ([4129eb5](https://github.com/Martin-Rancourt/spl-asdlc/commit/4129eb52f03f949cd86627f3f1be583fcc63a206))
* **method:** fix the spec review's gaps the owner approved ([#91](https://github.com/Martin-Rancourt/spl-asdlc/issues/91)) ([f3f9b5e](https://github.com/Martin-Rancourt/spl-asdlc/commit/f3f9b5e6408d88409516419027c30d765c8c33da))


### Tests

* **job:** give each test its own configuration directory ([#93](https://github.com/Martin-Rancourt/spl-asdlc/issues/93)) ([aabb443](https://github.com/Martin-Rancourt/spl-asdlc/commit/aabb443c80b299939451db3ed7316462d66b4000))

## [1.2.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.1.1...v1.2.0) (2026-10-18)


### Features

* **bridge:** pause a project or hold a release's GO without touching its host ([#82](https://github.com/Martin-Rancourt/spl-asdlc/issues/82)) ([34b71bd](https://github.com/Martin-Rancourt/spl-asdlc/commit/34b71bdc80bdf670bb30c928bf6c5af1d57134ae))
* **release:** retract a release whose publication failed before deploying ([#81](https://github.com/Martin-Rancourt/spl-asdlc/issues/81)) ([c160e3c](https://github.com/Martin-Rancourt/spl-asdlc/commit/c160e3cbdfb954fc64e11b0f17bd35f8f90caa6a))
* **release:** the publication reads the gate workflow from the configuration ([#80](https://github.com/Martin-Rancourt/spl-asdlc/issues/80)) ([2564333](https://github.com/Martin-Rancourt/spl-asdlc/commit/2564333443faee271d9a82502a40f2e7a4ce1694))
* **tracker:** create the bridge's items in the configured tracker project ([#76](https://github.com/Martin-Rancourt/spl-asdlc/issues/76)) ([526c178](https://github.com/Martin-Rancourt/spl-asdlc/commit/526c178904dc2310c0e3e5b844ebcf74d09c91fa))


### Bug Fixes

* **release:** find the gate's automatic rerun on the default branch's head ([#77](https://github.com/Martin-Rancourt/spl-asdlc/issues/77)) ([b555114](https://github.com/Martin-Rancourt/spl-asdlc/commit/b555114a548d8ca65d91419f620a4c4a53a39388))
* **tracker:** find the bridge's items even when their description loses its marker ([#83](https://github.com/Martin-Rancourt/spl-asdlc/issues/83)) ([4dcbd6c](https://github.com/Martin-Rancourt/spl-asdlc/commit/4dcbd6cac7ea9eb31aa230bcb7d6ddb41fe029f8))

## [1.1.1](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.1.0...v1.1.1) (2026-10-16)


### Bug Fixes

* **release:** one note write, In Progress during its cycle, doctor's owner line, end marker ([#74](https://github.com/Martin-Rancourt/spl-asdlc/issues/74)) ([ec6c8ce](https://github.com/Martin-Rancourt/spl-asdlc/commit/ec6c8cedbb1c534e53df0af6811f4894d768265c))

## [1.1.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v1.0.0...v1.1.0) (2026-10-15)


### Features

* **release:** the release issue is assigned to the project's owner ([#72](https://github.com/Martin-Rancourt/spl-asdlc/issues/72)) ([bca824b](https://github.com/Martin-Rancourt/spl-asdlc/commit/bca824b6060761bed97b260354e5a3120fda7b26))


### Bug Fixes

* **test:** the default-file check passes on Windows ([#71](https://github.com/Martin-Rancourt/spl-asdlc/issues/71)) ([c7a5230](https://github.com/Martin-Rancourt/spl-asdlc/commit/c7a5230518dc13e6bf7fec3cdfb6be009818225a))

## [1.0.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v0.3.0...v1.0.0) (2026-10-15)


### ⚠ BREAKING CHANGES

* **tick:** a draft PR no longer moves its ticket (put back in draft before its round, on a ticket past the merge, or holding a complete ticket In Progress); `required-check` fails on every draft PR; the release note no longer reads the CHANGELOG for PRs without a ticket.
* `release.registry_path` and `release.business_rule_paths` are removed; a configuration that writes them is refused as an unknown key. A project moves its `docs/business-rules.md` rows into `.spl-asdlc/business-rules/<ID>.md` files.
* **release:** the cycle prepares its version and notes itself, without release-please (SID-1058) ([#64](https://github.com/Martin-Rancourt/spl-asdlc/issues/64))

### Features

* **release:** the cycle prepares its version and notes itself, without release-please (SID-1058) ([#64](https://github.com/Martin-Rancourt/spl-asdlc/issues/64)) ([f0155e1](https://github.com/Martin-Rancourt/spl-asdlc/commit/f0155e1b9b90a777b3a2084ceb43921e73fb6c3b))
* the code and the reference follow the method page ([#69](https://github.com/Martin-Rancourt/spl-asdlc/issues/69)) ([9819488](https://github.com/Martin-Rancourt/spl-asdlc/commit/981948879c635c3fe16e54921edbb75b5f8d0d03))


### Bug Fixes

* **release:** a product's first release is measured from the repository's root ([#63](https://github.com/Martin-Rancourt/spl-asdlc/issues/63)) ([4342944](https://github.com/Martin-Rancourt/spl-asdlc/commit/434294464794fda4bd466bdf1fd3e7b19ae20b8d))
* **release:** the cut reads the method's releases with a token scoped to its repository ([#65](https://github.com/Martin-Rancourt/spl-asdlc/issues/65)) ([f6ebbeb](https://github.com/Martin-Rancourt/spl-asdlc/commit/f6ebbebc12e70d4234c9ece700f3e21ed53b884e))
* the light flow runs alone, and every step can be taken over by hand (SID-1052) ([#59](https://github.com/Martin-Rancourt/spl-asdlc/issues/59)) ([ddb527b](https://github.com/Martin-Rancourt/spl-asdlc/commit/ddb527b08116469fb5ec369ddb472ea8a8c8b4f7))
* **tick:** draft PRs out of the flow, release notes from every PR, clearer texts ([#70](https://github.com/Martin-Rancourt/spl-asdlc/issues/70)) ([f2d9622](https://github.com/Martin-Rancourt/spl-asdlc/commit/f2d9622793054447cb2af65f39d9dc27a088115f))


### Documentation

* approval pass on the specification ([#66](https://github.com/Martin-Rancourt/spl-asdlc/issues/66)) ([441a4dd](https://github.com/Martin-Rancourt/spl-asdlc/commit/441a4ddc18b1a31aacb7be2ca3eab0406dd064e1))
* the method in ten minutes ([#67](https://github.com/Martin-Rancourt/spl-asdlc/issues/67)) ([22ab0b0](https://github.com/Martin-Rancourt/spl-asdlc/commit/22ab0b09427bd0fa8f52d1289d960e53e6766360))
* the method, the owner's second review ([#68](https://github.com/Martin-Rancourt/spl-asdlc/issues/68)) ([50c5ea9](https://github.com/Martin-Rancourt/spl-asdlc/commit/50c5ea97acf5e6b82135d1013ca55e6ac5ca4231))


### Chores

* **release:** merge release/2026-10-11-19-02-utc back into main ([52c0430](https://github.com/Martin-Rancourt/spl-asdlc/commit/52c04305c89e45a9df856fdf91e7812bcd90c57e))


### Continuous Integration

* a staging channel rebuilds the bridge from main for the sandbox (SID-1054) ([#62](https://github.com/Martin-Rancourt/spl-asdlc/issues/62)) ([273a2aa](https://github.com/Martin-Rancourt/spl-asdlc/commit/273a2aadd6d352638f7f904860d1b44a43a88b17))
* develop spl-asdlc with GitHub Flow and release-please on main ([#60](https://github.com/Martin-Rancourt/spl-asdlc/issues/60)) ([82711a8](https://github.com/Martin-Rancourt/spl-asdlc/commit/82711a876443018135fbc030f1aa01e94f85592f))
* **pr:** the latest published release must read this repository's spl-asdlc.toml ([#58](https://github.com/Martin-Rancourt/spl-asdlc/issues/58)) ([a7671ee](https://github.com/Martin-Rancourt/spl-asdlc/commit/a7671eebf05b7a061939a3493dc3c2eb2fc7e6ef))

## [0.3.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v0.2.0...v0.3.0) (2026-10-11)


### Features

* **config:** this repository runs the light setup ([#54](https://github.com/Martin-Rancourt/spl-asdlc/issues/54)) ([9fb297b](https://github.com/Martin-Rancourt/spl-asdlc/commit/9fb297b4732e8d24b0bd0bc74d142eda88e94f42))


### Bug Fixes

* trial 2 fixes, in one PR (SID-1041) ([#50](https://github.com/Martin-Rancourt/spl-asdlc/issues/50)) ([088cf30](https://github.com/Martin-Rancourt/spl-asdlc/commit/088cf30f8aaa5f1961cd1c472fd30e68e642138f))


### Documentation

* **setup:** a light configuration template by default, with the steps to add each layer (SID-1017) ([#55](https://github.com/Martin-Rancourt/spl-asdlc/issues/55)) ([e9533f3](https://github.com/Martin-Rancourt/spl-asdlc/commit/e9533f3f54417907351d498773b502e838c6c9d2))


### Chores

* **release:** merge release/2026-10-10-16-54-utc back into main ([8c9b770](https://github.com/Martin-Rancourt/spl-asdlc/commit/8c9b770ad6640a4597fd23319bbd2c61247d92db))

## [0.2.0](https://github.com/Martin-Rancourt/spl-asdlc/compare/v0.1.0...v0.2.0) (2026-10-11)


### Features

* **ci:** pr-title, pr-guards and the required-check aggregator (step 3, lot 1) ([49c2dd0](https://github.com/Martin-Rancourt/spl-asdlc/commit/49c2dd0918337828d496f21d540662a248b89f2b))
* **ci:** pr-title, pr-guards and the required-check aggregator (step 3, lot 1) ([a7d1ce3](https://github.com/Martin-Rancourt/spl-asdlc/commit/a7d1ce335161b4b8fe02e9a13c0239cab246d246))
* **ci:** release-cut, release-gate and its auto-rerun (step 3, lot 2) ([4af329a](https://github.com/Martin-Rancourt/spl-asdlc/commit/4af329af46dc028e0f56062b67709c52042c07e5))
* **ci:** release-cut, release-gate, release-publish (step 3, lots 2 and 3) ([7875f4e](https://github.com/Martin-Rancourt/spl-asdlc/commit/7875f4e24120110e68fbc7ae977411067b620dd6))
* **ci:** release-publish in three stages, verify, record-deployed, close (step 3, lot 3) ([5c6e7c5](https://github.com/Martin-Rancourt/spl-asdlc/commit/5c6e7c52ba95cc4c3a1385c92199f4b0614c1693))
* **closure:** archive the items the cycle resolved (SID-978) ([#34](https://github.com/Martin-Rancourt/spl-asdlc/issues/34)) ([8b246ca](https://github.com/Martin-Rancourt/spl-asdlc/commit/8b246ca07371344f2c10084ca7b36cbe2c8029aa))
* **closure:** unassign a ticket the closure reopens (SID-896) ([a3e8028](https://github.com/Martin-Rancourt/spl-asdlc/commit/a3e802837cf2050e1f64e23c4a7d32ca19221d36))
* **closure:** unassign a ticket the closure reopens (SID-896) ([fe4d967](https://github.com/Martin-Rancourt/spl-asdlc/commit/fe4d9675fe2e6bf3a0e94654c347b3bf88a0dec7))
* **config:** a project may have no release cycle; a merged ticket is Done (SID-1015) ([#42](https://github.com/Martin-Rancourt/spl-asdlc/issues/42)) ([c8f60c2](https://github.com/Martin-Rancourt/spl-asdlc/commit/c8f60c2a0fd30230b5fb3c95c8aa67d1133b73b4))
* **config:** merge an instance overlay kept outside the repository ([37369c3](https://github.com/Martin-Rancourt/spl-asdlc/commit/37369c396c477464ed54e467462a9611ce47779a))
* **config:** merge an instance overlay kept outside the repository ([622effa](https://github.com/Martin-Rancourt/spl-asdlc/commit/622effada1d76200c5db8dec32f90ec9288c173e))
* **config:** name the coordinator who receives the consolidation item (SID-959) ([#35](https://github.com/Martin-Rancourt/spl-asdlc/issues/35)) ([2f2863a](https://github.com/Martin-Rancourt/spl-asdlc/commit/2f2863ac48a16df190eb73aa271864d06b6b9f14))
* **doctor:** report every ruleset the repository procedure requires (SID-957) ([#29](https://github.com/Martin-Rancourt/spl-asdlc/issues/29)) ([a659470](https://github.com/Martin-Rancourt/spl-asdlc/commit/a659470bb87b54814dd411b5b1a6a0d112e46357))
* **release:** a red gate opens an urgent gate-fix ticket; the validation sub-task is urgent (SID-976) ([#31](https://github.com/Martin-Rancourt/spl-asdlc/issues/31)) ([0dad7b4](https://github.com/Martin-Rancourt/spl-asdlc/commit/0dad7b480521969d4b1efd809109ddb3c2e43781))
* **release:** a release may have no QA angle; the GO is the gate (SID-1016) ([#41](https://github.com/Martin-Rancourt/spl-asdlc/issues/41)) ([83bc898](https://github.com/Martin-Rancourt/spl-asdlc/commit/83bc8982c2b03d37d054d1604e6392ecadf756fd))
* **release:** angle items in the normal flow, consolidation as the overall review (SID-980) ([#36](https://github.com/Martin-Rancourt/spl-asdlc/issues/36)) ([47fe4c2](https://github.com/Martin-Rancourt/spl-asdlc/commit/47fe4c26b4e2e6548665d21aade8a4a949ddbc5b))
* **review:** a project may configure no PR reviewer; the bridge merges on CI (SID-1014) ([#40](https://github.com/Martin-Rancourt/spl-asdlc/issues/40)) ([1591129](https://github.com/Martin-Rancourt/spl-asdlc/commit/1591129cc5d4cbd3dc837848e18f22bd76eee899))
* **texts:** embed the method's protocol in every review and consolidation item (SID-958) ([#30](https://github.com/Martin-Rancourt/spl-asdlc/issues/30)) ([3135b75](https://github.com/Martin-Rancourt/spl-asdlc/commit/3135b75e210d9280348652d38402fde4b150a96d))
* this repository's own spl-asdlc.toml, neutral ([60dc456](https://github.com/Martin-Rancourt/spl-asdlc/commit/60dc4563303c7bd66f85500d53a325f3c06b1389))
* this repository's own spl-asdlc.toml, neutral ([ef86dd3](https://github.com/Martin-Rancourt/spl-asdlc/commit/ef86dd3347c96cbda2b68d92aad3ef75fd8396d7))
* **tick:** one PR per ticket by default, the state precedence, a round scoped to its PR (SID-891) ([ea69278](https://github.com/Martin-Rancourt/spl-asdlc/commit/ea69278028aa0d68bf8eb393514bc8245d02fe81))
* **tick:** Post Deploy validation sub-task; Done once every box is checked (SID-887) ([4bf4a34](https://github.com/Martin-Rancourt/spl-asdlc/commit/4bf4a340ed2be7bf135934fef6d403fba95485e6))
* **tick:** post-deploy validation, Post Deploy to Done at the tick ([f9033f0](https://github.com/Martin-Rancourt/spl-asdlc/commit/f9033f0f59c1fe2beba98427b2787f97a609a8c1))
* **tick:** several PRs per ticket, rounds scoped to their PR, state rules in order ([1f4b911](https://github.com/Martin-Rancourt/spl-asdlc/commit/1f4b911d9df9bdf17d8daeb5398cfe6f76bd57b3))
* **tick:** the nits work carries a full contract, to triage; grouping per tracker (SID-901) ([6f75773](https://github.com/Martin-Rancourt/spl-asdlc/commit/6f75773a9208942ca9ca2c9f3b72d6f3eaa4b3fa))
* **tick:** the nits work carries a full contract, to triage; grouping per tracker (SID-901) ([4479e9c](https://github.com/Martin-Rancourt/spl-asdlc/commit/4479e9cca8728fc5d8a199f79e624a849dc1e855))
* **tick:** the release round and brief wait for a green gate ([a464171](https://github.com/Martin-Rancourt/spl-asdlc/commit/a4641712bd469be3855b48f3e03db08d12cac4bc))
* **tick:** the release round and brief wait for a green gate (SID-888) ([6d34775](https://github.com/Martin-Rancourt/spl-asdlc/commit/6d347753e90c4df5db086504625a05d6a2279811))


### Bug Fixes

* **ci:** the review of step 3, lot 1 ([f256d8e](https://github.com/Martin-Rancourt/spl-asdlc/commit/f256d8eb549ac7f9704aca0de35a2b72b6773345))
* **ci:** the review of step 3, lots 2 and 3 ([6c1bbff](https://github.com/Martin-Rancourt/spl-asdlc/commit/6c1bbffdcd87c7ed15b6cc491b64ebd1c18e0e01))
* **config:** keep this repository's own file readable by the installed bridge ([2b7734d](https://github.com/Martin-Rancourt/spl-asdlc/commit/2b7734d2360b1d1080423a8e27b14b6cc724f2e8))
* **config:** one overlay per configuration; an odd sibling is an error ([1a95dd7](https://github.com/Martin-Rancourt/spl-asdlc/commit/1a95dd719c937fa6a8bf5cc474f0ce85a2c9ceac))
* **config:** this repository's own file stays readable by the installed bridge ([c87cf26](https://github.com/Martin-Rancourt/spl-asdlc/commit/c87cf26b5e5956f23b203a6a3c6541b828294f9e))
* **qa:** associate security report with SID-1027 ([1c0a685](https://github.com/Martin-Rancourt/spl-asdlc/commit/1c0a6852f2d91f0a3894ef5cf57620bca20264d1))
* **qa:** the report names its angle sub-item, not the reviewer (BR-ASDLC-001) ([0aea3bf](https://github.com/Martin-Rancourt/spl-asdlc/commit/0aea3bfd6f0a94b374bd42447ab0f27a403f8ddb))
* **review:** recognise an App's login however it is spelt; say why a PR waits (SID-1008) ([#39](https://github.com/Martin-Rancourt/spl-asdlc/issues/39)) ([a82910f](https://github.com/Martin-Rancourt/spl-asdlc/commit/a82910fabe07066c0c60644ba5fd59d8eae4a83a))
* **rule-zero:** allow this product's repository slug, as BR-ASDLC-001 says ([4a5ad31](https://github.com/Martin-Rancourt/spl-asdlc/commit/4a5ad31ed67c083f62aa04b0ef0261775e7ec7c1))
* **rule-zero:** allow this product's repository slug, as BR-ASDLC-001 says ([e31a07c](https://github.com/Martin-Rancourt/spl-asdlc/commit/e31a07c91e51ef10c63d68d36e98f37c60772f2c))
* **security:** validate redirects before following ([bcca257](https://github.com/Martin-Rancourt/spl-asdlc/commit/bcca25777f720fa2175acaf8768a4043d447fdc7))
* **security:** validate redirects before following (SID-1023) ([9e2117f](https://github.com/Martin-Rancourt/spl-asdlc/commit/9e2117fcd35ff4deaace63319c80508fdb5a9bb5))
* **tick:** close a multi-component release; the gate record is no tip gap ([163949a](https://github.com/Martin-Rancourt/spl-asdlc/commit/163949ac96a1530a9136eea6142278edf83ea51b))
* **tick:** close a multi-component release; the gate record is no tip gap ([9103b83](https://github.com/Martin-Rancourt/spl-asdlc/commit/9103b83b3ddd9f300adc8be41b595de2a2761bac))
* **tick:** the review of SID-887 ([6953723](https://github.com/Martin-Rancourt/spl-asdlc/commit/6953723ed462e690aed5fcfec593510b750fb365))
* **tick:** the review of SID-891 ([2feedac](https://github.com/Martin-Rancourt/spl-asdlc/commit/2feedac897e32694b732732d42f48f63a2d8104a))


### Documentation

* **livela:** the arrow goes from Livela to ASDLC; transitions ignore locks ([cc5b89f](https://github.com/Martin-Rancourt/spl-asdlc/commit/cc5b89f6bb86465e351842f7793c31b5610c20ab))
* **livela:** the arrow goes from Livela to ASDLC; transitions ignore locks (SID-898, SID-899) ([b7d5647](https://github.com/Martin-Rancourt/spl-asdlc/commit/b7d56472bda4d0427895ae24139d6cc3ccb055cb))
* name this repository's CI workflows in the README and BR-ASDLC-001 ([b05b3ba](https://github.com/Martin-Rancourt/spl-asdlc/commit/b05b3baafd8abfdc07da8f105ba1885aec493066))
* say where the instance overlay lives on the bridge's host ([36fa8b3](https://github.com/Martin-Rancourt/spl-asdlc/commit/36fa8b346ab6f180b85797dcfb2acf73a03e67e8))
* **setup:** add the project templates, the example callers and this repository's release files ([1a8ce1d](https://github.com/Martin-Rancourt/spl-asdlc/commit/1a8ce1da84fcbc061eed319ef8a853b43d2323c9))
* **setup:** add the project templates, the example callers and this repository's release files ([95361fa](https://github.com/Martin-Rancourt/spl-asdlc/commit/95361fa519de906d7e4544920469cbad7f2daabe))
* **setup:** the bridge runs a published release and reads a local configuration (SID-986) ([#37](https://github.com/Martin-Rancourt/spl-asdlc/issues/37)) ([a1994d1](https://github.com/Martin-Rancourt/spl-asdlc/commit/a1994d1388cd4ec946756f4208de497ce37e8251))
* **spec:** the closure judges a ticket for the release that ships its latest PR ([8e83cb9](https://github.com/Martin-Rancourt/spl-asdlc/commit/8e83cb987d152cdd9b6d943f46bddb8cad7b3897))
* **spec:** the run journal follows the order of SID-888 ([1afcf29](https://github.com/Martin-Rancourt/spl-asdlc/commit/1afcf29c0762f834b220179637bf688feabb887e))


### Style

* rustfmt ([d3ef145](https://github.com/Martin-Rancourt/spl-asdlc/commit/d3ef1458b164f943c377d0d6e07fd81b5285ed32))


### Chores

* merge origin/main into feat/nits-contract ([0b81edd](https://github.com/Martin-Rancourt/spl-asdlc/commit/0b81eddc153432bd36243b538888a94a8de7841f))
* **qa:** add security report for v0.2.0-rc.2 ([215843a](https://github.com/Martin-Rancourt/spl-asdlc/commit/215843aae1ce852af84711e12a8c2f82b969429c))
* **qa:** associate security report with SID-1029 ([04fb0fe](https://github.com/Martin-Rancourt/spl-asdlc/commit/04fb0fef4194207094eee9412e3877680cb451f5))
* **qa:** security report for v0.2.0-rc.2 (SID-1029) ([069c2f6](https://github.com/Martin-Rancourt/spl-asdlc/commit/069c2f6e0941bef98eed05b1314269e907b13f33))


### Refactoring

* **ci:** name the reusable workflows asdlc-* ([2b9491b](https://github.com/Martin-Rancourt/spl-asdlc/commit/2b9491b8c5889179f6100f009721ae9bf1aea164))
* **config:** remove the tracker status mapping (SID-977) ([#32](https://github.com/Martin-Rancourt/spl-asdlc/issues/32)) ([a0cd61b](https://github.com/Martin-Rancourt/spl-asdlc/commit/a0cd61b308f5630f0de4ff1802a2f581da63b38d))


### Tests

* **ci:** stub commands for the workflow tests ([8468d35](https://github.com/Martin-Rancourt/spl-asdlc/commit/8468d3525fac57a3acf35b9e66294ebb8b55511f))


### Continuous Integration

* **binaries:** build the Intel macOS binary on macos-15-intel ([d6ef616](https://github.com/Martin-Rancourt/spl-asdlc/commit/d6ef616bd3cebe22b8082bf0d1128640f9ef989e))
* **release:** the v0.2.0 publication allows rc.2's own QA report ([#52](https://github.com/Martin-Rancourt/spl-asdlc/issues/52)) ([75abe3c](https://github.com/Martin-Rancourt/spl-asdlc/commit/75abe3c412b42f3c6ff93c3cbe85135c8ffc6086))
* run the checks on Linux only; macOS and Windows at version tags ([1f6990d](https://github.com/Martin-Rancourt/spl-asdlc/commit/1f6990db0f43aafc434e68a5735e1663bb998509))
* run the checks on Linux only; macOS and Windows at version tags ([40f4618](https://github.com/Martin-Rancourt/spl-asdlc/commit/40f46185ae536381538fee051edf6e3b4477f339))
* run this repository's CI on its own reusable workflows ([35a8cde](https://github.com/Martin-Rancourt/spl-asdlc/commit/35a8cde82342bdbb9cb6420c41b78be9202d31d9))
* run this repository's CI on its own reusable workflows ([c45de1b](https://github.com/Martin-Rancourt/spl-asdlc/commit/c45de1b2f5798ded28da0d07ed5916bbb22205ea))
* the Rust cache never cleans the runner's cargo bin directory (SID-987) ([#38](https://github.com/Martin-Rancourt/spl-asdlc/issues/38)) ([43ab28a](https://github.com/Martin-Rancourt/spl-asdlc/commit/43ab28a14b4a2f3f326f447bb61b50faa1b6475a))
