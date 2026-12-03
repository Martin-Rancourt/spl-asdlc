# Q8MV — Every PR review angle and consolidation is created urgent.

Status: Enforced

## Rule

Every PR review item the bridge creates, each angle and the consolidation, has urgent priority, whether or not the PR belongs to a release. Release QA angles and their consolidation remain urgent. This lets reviews pass a host's token guard when budgets are tight. Accepted non-blocking release findings remain ordinary tickets at normal priority (BR-ASDLC-022).

## Evidence

ASDLC-27KN: ordinary PR reviews must pass the same budget guard as release reviews; the bridge knows their purpose when it creates them.

## Test

`tick::tests::an_ordinary_pr_creates_every_angle_and_its_consolidation_urgent`, `tick::release_tests::a_releases_angles_and_consolidation_stay_urgent`, `tick::release_tests::the_merged_verdict_files_its_accepted_findings_once_and_closes_the_coordination`.
