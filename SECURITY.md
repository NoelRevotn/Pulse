# Security Policy

## Supported versions

Pulse is in pre-release. Only the latest published version receives security fixes.

## Reporting a vulnerability

Please **do not open a public issue** for security problems.

Report it privately through GitHub: go to the repository's **Security** tab and choose **Report a vulnerability**. Include:

- What the problem is and its possible impact.
- Steps to reproduce it, and the Pulse version and operating system.

You will get an acknowledgement as soon as possible, and the fix will be coordinated with you before any public disclosure.

## What Pulse does and does not do

Knowing the design helps judge what counts as a vulnerability:

- Pulse runs locally. It makes **no network requests** and sends **no telemetry**.
- It stores session **metadata only** (status, tool names, token counts, timings) under `~/.pulse/`. It never stores prompt or response text.
- It edits the coding agent's settings file (for example `~/.claude/settings.json`) only during `pulse setup` and `pulse uninstall`, after making a backup and asking for confirmation.
