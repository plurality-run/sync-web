# Security Policy

Please do not open public issues for suspected vulnerabilities.

Use GitHub private vulnerability reporting if it is enabled for this repository. If it is not available, contact the project maintainers through an appropriate private channel and include enough detail to reproduce or assess the issue.

## Scope

Security-relevant reports include, but are not limited to:

- authentication, session, or API-token bypasses
- journal/interface authorization bugs
- bridge trust, proof, signature, or synchronization integrity issues
- secret exposure in configuration, logs, release artifacts, documentation, or public APIs
- deployment defaults that expose privileged operations unintentionally
- vulnerabilities in release, container, or binary distribution workflows

Dependency scanner findings are most useful when accompanied by exploitability or reachability context for this project.

## Supported versions

Before `1.0.0`, only the latest stable minor release series receives security fixes. Fixes for that series are published as new patch releases; users should run the latest patch.

When a new stable minor release ships, the previous series reaches end of support and no longer receives security fixes. Prereleases do not change which series is supported. Any exceptions will be announced explicitly.

## Handling sensitive material

Do not include real secrets, private keys, access tokens, private journal data, database dumps, or production logs containing sensitive content in public reports. Redact secrets from command output and logs. Coordinate privately before sharing sensitive artifacts.
