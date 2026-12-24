# Cam Kernel SU root provider (LKM)

Status: approved 2026-12-24.

## Intent

Offer Cam Kernel SU (`peo1108/Cam-Kernel-SU`) in the root wizard beside KernelSU,
KernelSU Next and BakaSU: LTBox downloads, patches, flashes and installs the Manager.

## Goals

- A **Cam Kernel SU** card with its own icon in the KernelSU family, described in all 7 languages.
- Default to the latest stable release, and always list it: Cam publishes many betas, which
  push the stable release out of the five most recent. Betas and nightlies stay selectable.
- Pick the module by the device kernel; with no matching module, stop before flashing.
- Keep the name `camsu.ko` in the ramdisk. Refuse an image that already holds Cam.
- Turn off self-update from the upstream LTBox repo, which would overwrite this build.

## Non-goals

- Cam's prebuilt GKI kernels (TB323FU): a later change.
- Any change to the other root providers' behavior.
- Flashing a real device as part of this work.

## Constraints

- Cam names its files `lkm-aarch64-<kmi>_camsu.ko` and `caminit-aarch64`; `caminit` loads
  `/camsu.ko` and falls back to `/kernelsu.ko`.
- No root seed is needed: the Cam kernel grants root to `cam.caesar.vn` when it is signed with
  the Manager key.

## Approaches

1. **Provider in the KernelSU family** (picked): reuses download, AVB and flash code; small diff.
2. Existing "local files" provider: works without code, but every file is fetched by hand.
3. A separate root family: duplicates the KernelSU route for no gain.

LKM only was picked over LKM + GKI, which needs its own kernel checks and boot packing.

## Left to the builder

Icon drawing, wording, where the module name is stored, and how self-update is disabled.
