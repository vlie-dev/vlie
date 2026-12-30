# AI usage policy

Vlie welcomes the thoughtful use of AI coding tools for development,
testing, refactoring, and documentation, provided a human contributor
takes full technical and legal responsibility for the result.

## Human accountability

A human contributor owns every commit, pull request, and issue submitted
to this repository:

- **Understand every line:** read, understand, and verify all code,
  tests, and documentation before submitting. Do not open a pull request
  that you cannot explain and defend during code review.
- **Verify locally:** run the verification tiers in
  [WORKFLOW.md](WORKFLOW.md) before opening or updating a pull request.
  Never weaken a test, lower a lint, narrow a harness filter, or rewrite
  a baseline to make generated code pass.
- **DCO and commit signing:** only a human contributor can certify the
  [Developer Certificate of Origin](https://developercertificate.org/)
  and sign a commit (`git commit -S -s`). Do not add an AI tool as a
  `Signed-off-by` author.

## Clean-room and licensing

AI-assisted contributions are subject to the exact same provenance and
licensing rules as hand-written code. Follow
[CLEAN_ROOM.md](CLEAN_ROOM.md):

- Do not include proprietary source code, confidential employer or NDA
  materials, or non-public documents in prompts, context, or fine-tuning
  inputs.
- Do not paste copyleft or license-incompatible source code into an AI
  tool to port, translate, or reproduce it, and do not ask an AI tool to
  imitate a proprietary or license-incompatible implementation.
- Check generated output for verbatim third-party code or incompatible
  license headers before committing.

## Quality bar and scope

AI tools make it easy to produce large diffs quickly, which increases
review load if changes are not carefully scoped:

- Follow the repository's [agent instructions](AGENTS.md),
  [coding guidelines](CODING_GUIDELINES.md), and
  [testing guidelines](TESTING_GUIDELINES.md).
- Keep pull requests small, focused on a single issue or specification
  change, and free of unrelated churn.
- Keep issue reports, reproductions, and review comments concise,
  factual, and verified against the current repository. Do not paste
  raw, unedited AI transcripts as issues, pull request descriptions, or
  review comments.
- Maintainers may close unverified, low-effort, or speculative
  AI-generated pull requests and issues without detailed review.

## Disclosure

When a pull request includes substantial AI-assisted work, note that
briefly in a PR comment along with how you verified the change (keep the
PR description itself short so it serves as the squash commit message
per [WORKFLOW.md](WORKFLOW.md)).
