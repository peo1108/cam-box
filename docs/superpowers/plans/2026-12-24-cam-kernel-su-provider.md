# Cam Kernel SU Provider Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Root with Cam Kernel SU (LKM) from the LTBox wizard.

**Architecture:** A new `CamKernelSU` provider in the KernelSU family. The payload selectors learn Cam's file names; the work directory keeps `kernelsu.ko` / `init`, and only the ramdisk entry name differs by provider.

**Tech Stack:** Rust 1.100.1, iced GUI, magiskboot cpio.

**Spec:** docs/superpowers/specs/2026-12-24-cam-kernel-su-provider-design.md

## Global Constraints

- Repo `peo1108/Cam-Kernel-SU`; nightly `build-manager.yml` on `main`; tag workflow `release.yml`.
- Ramdisk module name `camsu.ko` for Cam, `kernelsu.ko` for every other provider.
- Other providers keep their behavior. LKM only. No device is flashed.

## Review Focus

- Image already holding Cam: refused (Task 1).
- Kernel with no Cam module, or 6.18 of unknown generation: nothing selected (Task 1).
- Only betas in the five newest releases: the stable release is still first (Task 2).
- Repo with prereleases only: the list still works (Task 2).
- x86_64 / riscv64 assets listed first: never picked (Task 1).

### Task 1: Patch crate provider

**Files:** `crates/ltbox-patch/src/ksu.rs`, `crates/ltbox-patch/src/root_pipeline/{mod,ksu,apk}.rs`

**Interfaces:** Produces `RootProvider::CamKernelSU`, `RootProvider::ksu_module_name(self) -> &'static str`, `ksu::patch_root_image(work_dir, target, module_name: &str)`.

- [ ] Tests: Cam 1.2.7 asset names select `lkm-aarch64-android15-6.6_camsu.ko`, `caminit-aarch64`, kg5/kg6 by generation, and none for 6.7; module names per provider; `camsu.ko` marker is refused.
- [ ] Run `cargo test -p ltbox-patch`; the new tests fail.
- [ ] Implement; accept `caminit` wherever `ksuinit` is matched and `_camsu.ko` beside `_kernelsu.ko`.
- [ ] Tests pass; run the ignored live download tests for `CamKernelSU`. Commit.

### Task 2: Release list with the stable release first

**Files:** `crates/ltbox-core/src/github.rs`

**Interfaces:** Produces `GitHubClient::recent_releases_stable_first(&self) -> Result<Vec<PublishedRelease>>`: newest stable, then the other newest releases, five at most.

- [ ] Tests: six betas newer than `cam-v1.2.7` give `cam-v1.2.7` first and five entries; prerelease-only input equals `recent_releases`.
- [ ] Fail, implement, pass, commit.

### Task 3: Wizard card and self-update

**Files:** `crates/ltbox-gui/src/{root_choice,main}.rs`, `src/update/root.rs`, `src/workers/root.rs`, `src/view/components/icons.rs`, `assets/icons/cam_kernelsu.svg`, `lang/*.json`, `tests/locale_guards.rs`, `README.md`

**Interfaces:** Consumes Tasks 1 and 2. Produces `Provider::CamKernelSU`, keys `provider_cam_ksu` and `provider_cam_ksu_desc`.

- [ ] Tests: the KernelSU family lists Cam; the locale guards include both keys; the update check is off.
- [ ] Fail, implement (Cam uses `recent_releases_stable_first`; `UPSTREAM_SELF_UPDATE = false` makes `check_for_update` return `None`), pass.
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, release build. Commit.
