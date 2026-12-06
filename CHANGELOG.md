# Changelog

All notable changes to Pulse are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Relicensed from MIT to Apache License 2.0, with a NOTICE file.

### Added
- Brand assets: the pulse-ring logo (`assets/logo.svg`, with a small variant for 24 px and below) and app icons in the Slate · Cyan palette; `node scripts/icons.mjs` regenerates them.

- Context % where no statusLine runs (desktop app): resolved like Claude Code resolves its auto-compact window, by reading its env, settings, model catalog and cached auto windows (read-only). Each % says how it was obtained (`statusline`, `rule` or `evidence`); when it cannot be known for sure, only the token count is shown. The terminal statusLine checks this resolution against Claude's own % on every render.
- Repository foundations: contributing guide, security policy, issue and pull request templates, editor and line-ending settings.
