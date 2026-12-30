# Changelog

All notable changes to this package are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

## 0.6.0 — 2026-12-30

- Requires laravel-rust 0.7 (`laravel-rust = "0.7"`). No code changes: the crate uses none of the APIs 0.6 and 0.7 changed. Applications on laravel-rust 0.5 keep using 0.5.x. Applications follow the [laravel-rust upgrade guide](https://github.com/laravel/rust-framework/blob/v0.7.0/docs/upgrade.md) (sections 0.6.0 and 0.7.0).

## 0.5.0 — 2026-12-24

- Requires laravel-rust 0.5 (`laravel-rust = "0.5"`). The crate uses none of the APIs 0.5 changed (job dispatch returning `Option`, the removed `retry_on_lost_connection`, the new `locale` fields on `config::app::App`), so there are no code changes. Applications follow the [laravel-rust upgrade guide](https://github.com/laravel/rust-framework/blob/v0.5.0/docs/upgrade.md).
- Dependencies: tokio 1.55.0, libc 0.2.192, thiserror 2.0.24, uuid 1.30.0 (lockfile).

## 0.4.0 — 2026-12-17

- Requires laravel-rust 0.4 (`laravel-rust = "0.4"`; array choices in validation rules, `load_where` on models, a lowercase `Ulid` type). The crate uses none of the changed APIs, so there are no code changes; see laravel-rust's upgrade guide for the application side. Support laravel-rust 0.4, thanks @MElkmeshi, #3.

## 0.3.0 — 2026-12-09

- Requires laravel-rust 0.3 (`laravel-rust = "0.3"`; unified database API without sqlx, CSRF mismatches answered with 403). The crate uses none of the changed APIs, so nothing else changes for it; see laravel-rust's upgrade guide for the application side. Support laravel-rust 0.3, thanks @MElkmeshi, #2.

## 0.2.0 — 2026-12-04

- Requires laravel-rust 0.2 (`laravel-rust = "0.2"`). The crate declares no migrations, so nothing else changes for it; see laravel-rust's upgrade guide for the application side (`migrations!` at module level, sticky connections by default).
- Allow laravel-rust 0.2, thanks @MElkmeshi, #1.

## 0.1.0 — 2026-12-02

First release, porting the core of kreait/laravel-firebase 7.3.0: projects and service account credentials, Cloud Messaging and Auth.
