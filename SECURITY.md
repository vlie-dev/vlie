# Security policy

## Supported versions

Security fixes are made for these versions:

| Vlie version  | Supported                                                             |
| ------------- | --------------------------------------------------------------------- |
| Before 1.0    | The latest release, including pre-releases                            |
| 1.0 and later | The latest release, which is on the latest minor of the current major |

Upgrade to a supported version to receive a fix. The user guide's
[Supported platforms and versions](guide/src/supported-platforms.md)
states the same window, with the platforms and versions Vlie supports.

## Report a vulnerability

Do not open a public issue, pull request, or discussion for a suspected
vulnerability. Use GitHub private vulnerability reporting: [report a
vulnerability][report], or choose **Report a vulnerability** on the
repository's **Security** tab.

Include the affected version (`vlie version`), the platform, the steps
or files that reproduce the problem, and what an attacker gains.

## Response targets

- We aim to acknowledge a report within 7 calendar days.
- We aim to give an initial assessment, accepting or declining the
  report with the reason, within 14 calendar days.

Keep the details private until a fix is released or we agree on a
disclosure date with you.

## Scope

These areas are in scope:

- **Extension sandbox:** an extension that reads, writes, runs, or
  connects to something the sandbox does not grant it, or that escapes
  its evaluation limits.
- **Workspace trust:** a way to run a workspace's build tools or other
  code before the user trusts that workspace, or to grant trust without
  the user's action.
- **Daemon channel:** unauthorized access to, or interference with, a
  local or remote daemon connection, in any release that provides one.
- **Release artifacts:** a published binary, editor package, checksum,
  signature, attestation, or SBOM that is tampered with or does not
  match its source, and weaknesses in the workflow that publishes them.

Running the build of a workspace you have trusted is expected behavior.
Report ordinary defects, such as a wrong diagnostic, as public issues.

[report]: https://github.com/vlie-dev/vlie/security/advisories/new
