# Agent Skills Audit & Installation Log

All skills were audited for provenance, SPDX/repo license, and executable scripts before installation via `skillshare` (with audit gate enabled; zero `--force` or `--skip-audit` overrides).

## 1. Audited & Installed Skills

| Repository | License | Selected Skills | Script Audit Notes | Status |
| --- | --- | --- | --- | --- |
| [`obra/superpowers`](https://github.com/obra/superpowers) | MIT | `systematic-debugging`, `test-driven-development`, `verification-before-completion` | Inspected `systematic-debugging/find-polluter.sh` (pure `find` bisection helper; no network/exfil). | Installed & synced |
| [`trailofbits/skills`](https://github.com/trailofbits/skills) | CC-BY-SA-4.0 | `rust-review`, `sharp-edges`, `property-based-testing`, `supply-chain-risk-auditor`, `cargo-fuzz` | Inspected `rust-review/scripts/*.py` (local deterministic plan/SARIF/artifact validators) & `supply-chain-risk-auditor/scripts/*.py` (stdlib + explicit `osv.dev`/`api.github.com`/`api.scorecard.dev` + local `cargo-audit`). | Installed & synced |
| [`gregorycarnegie/egui-agent-skills`](https://github.com/gregorycarnegie/egui-agent-skills) | MIT (with Qt-derived attribution) | `egui`, `egui-ui-design`, `egui-kittest`, `egui-review`, `egui-profiler` | Pure reference skills/Rust snippets; `scripts/check_skills.py` repo-only validator. | Installed & synced |
| [`sickn33/agentic-awesome-skills`](https://github.com/sickn33/agentic-awesome-skills) | MIT | `rust-pro`, `memory-safety-patterns`, `performance-engineer` | Markdown + reference docs only; zero executable scripts. | Installed & synced |
| [`nextlevelbuilder/ui-ux-pro-max-skill`](https://github.com/nextlevelbuilder/ui-ux-pro-max-skill) | MIT | `ui-ux-pro-max` | Already pre-installed locally. | Active |

## 2. Intentionally Excluded Skills & Rationale

- `gregorycarnegie/egui-agent-skills` -> **`eframe-project`**: Excluded because Stohs uses a custom lean Win32 + D3D11 + `accesskit_windows` host rather than `eframe`/`winit`/`wgpu` (to achieve near-zero tray idle RAM and reliable `windows-latest` WARP fallback).
- `trailofbits/skills` -> **`insecure-defaults`**: Is a Claude command/plugin directory rather than a `SKILL.md` skill; its security checklists are covered via `rust-review` and `sharp-edges`.
- Unrelated blockchain/web/cloud skills in `trailofbits/skills` and `sickn33/agentic-awesome-skills`: Excluded to keep agent context lean and focused on Rust, Win32, UI/UX, performance, and security auditing.
