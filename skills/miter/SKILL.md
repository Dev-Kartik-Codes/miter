---
name: miter
description: Write, verify, audit, and compile Miter (.mtr) programs using the miterc CLI with sound lifetime-free ownership, unified effects, and progressive formal contracts.
---

# Miter Language Skill

## Workflow
1. Write `.mtr` source using semicolon-free syntax, explicit parameter modes (`mut`, `move`, `view`), and explicit effect rows (`pure`, `total`, `needs { ... }`, `fails { ... }`).
2. Annotate critical code with `@tier(sealed)` or `@tier(contracted)`.
3. Run `./target/miterc check <file.mtr> --format json`.
4. Fix diagnostics using `code` and `fix_hint`:
   - `E_STORE_BORROWED_IN_SINK`: change parameter to `move` or pass `.clone()`.
   - `E_LIVE_VIEW_REASSIGN`: clone/own slice before mutating or reassigning lender.
   - `E_PATTERN_SHADOWS_CONST`: replace uppercase pattern binding with lowercase binding or guard.
   - `E_EFFECT_IN_PURE` / `E_MISSING_CAPABILITY`: declare `needs { ... }`, wrap with `provide { ... }`, or remove IO from `pure`/`total` fn.
   - `E_BOUNDS_UNPROVED` / `E_ENSURES_UNPROVED`: add `requires { i >= 0 && i < xs.len }` or loop/branch guard.
5. Run `./target/miterc audit <file.mtr>` to verify the Assurance Manifest and `./target/miterc run <file.mtr>` to execute.
