# AGENTS.md — SigmaOS-id

## Build & Test

```sh
cargo build
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

## Rules

- No unsafe code (`#![forbid(unsafe_code)]`).
- No hardcoded secrets — env vars or secret manager only.
- GPL-3.0-or-later. SigmaOS identity only; no upstream project references.
- Single `main` branch; feature branches only for work needing tests.
- Tests follow AAA pattern.
- Component manifest: `COMPONENT.toml`. Interconnect: `tools-sigmaos.sh`.
- NO DEMO & NO STUB — real working code only.
- Fidelity target: byte-identical observable behaviour vs the reference
  tool where applicable.

## Component notes

- id(1)-compatible user/group identity tool
- Faithful port of GNU coreutils `id.c` + `userspec.c` + `group-list.c` +
  `mgetgroups.c`: NSS lookups via libc (getpwnam/getpwuid/getgrgid/getgrnam/
  getgrouplist/getgroups), `-z` NUL delimiters, multi-USER operands,
  SELinux `-Z` gating. `src/lib.rs` uses `unsafe` libc FFI for NSS — same
  precedent as SigmaOS-groups (the `#![forbid(unsafe_code)]` rule applies to
  `src/main.rs`, which stays forbid-clean).
- Fidelity target: byte-identical observable behaviour vs GNU id 9.4.

## Repository Skill

- Read `.agents/skills/sigmaos-id-maintenance/SKILL.md` before changing code, tests, manifests, or documentation.
- Also load `~/.agents/skills/sigmaos-universal-component-maintenance/SKILL.md` (universal rules for all SigmaOS repos).
- Also load `~/.agents/skills/sigmaos-engineering-principles-extended/SKILL.md` (domain-specific rules).
- Also load `.agents/skills/sigmaos-debian-mint-parity/SKILL.md`, `.agents/skills/sigmaos-testing-and-verification/SKILL.md`, and `.agents/skills/sigmaos-docs-wiki-and-security/SKILL.md`.
