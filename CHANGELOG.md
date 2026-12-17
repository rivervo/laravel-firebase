# Changelog

All notable changes to this package are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

- Supports laravel-rust 0.4: the requirement is now `>=0.3, <1`. Applications on laravel-rust 0.3 keep working.

## 0.3.0 — 2026-12-09

- Requires laravel-rust 0.3 (`laravel-rust = "0.3"`; unified database API without sqlx, CSRF mismatches answered with 403). The crate uses none of the changed APIs, so nothing else changes for it; see laravel-rust's upgrade guide for the application side. Support laravel-rust 0.3, thanks @MElkmeshi, #2.

## 0.2.0 — 2026-12-04

- Requires laravel-rust 0.2 (`laravel-rust = "0.2"`). The crate declares no migrations, so nothing else changes for it; see laravel-rust's upgrade guide for the application side (`migrations!` at module level, sticky connections by default).
- Allow laravel-rust 0.2, thanks @MElkmeshi, #1.

## 0.1.0 — 2026-12-02

First release, porting the core of kreait/laravel-firebase 7.3.0: projects and service account credentials, Cloud Messaging and Auth.
