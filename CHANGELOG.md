# Changelog

All notable changes to this package are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

## 0.2.0 — 2026-12-04

- Requires laravel-rust 0.2 (`laravel-rust = "0.2"`). The crate declares no migrations, so nothing else changes for it; see laravel-rust's upgrade guide for the application side (`migrations!` at module level, sticky connections by default).
- Allow laravel-rust 0.2, thanks @MElkmeshi, #1.

## 0.1.0 — 2026-12-02

First release, porting the core of kreait/laravel-firebase 7.3.0: projects and service account credentials, Cloud Messaging and Auth.
