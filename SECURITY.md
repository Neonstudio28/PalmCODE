# Security policy

## Supported versions

PalmCODE is pre-1.0. Security fixes are applied to the `main` branch and the
latest published release; older development snapshots are not supported.

## Reporting a vulnerability

Please do not open a public GitHub issue for a security report.

Email [contact@usepalm.tech](mailto:contact@usepalm.tech) with the subject
line `PalmCODE security report`. If GitHub private vulnerability reporting is
available for this repository, you may use that instead.

Include:

- the affected version or commit;
- the macOS version and hardware architecture;
- a description of the impact;
- steps to reproduce or a proof of concept;
- whether any credentials, files or user data are exposed.

Do not include real API keys, access tokens or private user data in the report.
Redact secrets before attaching logs.

We will acknowledge reports as soon as practical, investigate, and coordinate
a fix and disclosure timeline with the reporter when needed.

## Credential-handling notes

PalmCODE is designed to store provider API keys in the macOS Keychain. Vendor
CLI accounts are authenticated by the vendors' own command-line tools;
PalmCODE should not copy their tokens into files or logs. Reports about any
credential leakage, unsafe permissions model, command injection or unintended
network transmission are especially important.
