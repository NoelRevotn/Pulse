# Changelog

All notable changes to Pulse are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Relicensed from MIT to Apache License 2.0, with a NOTICE file.

### Added

- Context % where no statusLine runs (desktop app): the statusLine learns each model's divisor in `~/.pulse/models.json`, and the % is estimated from transcript tokens only once those predictions are proven right; otherwise only the token count is known.
- Repository foundations: contributing guide, security policy, issue and pull request templates, editor and line-ending settings.
