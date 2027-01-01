# Miter v0.1 Normative Mini-Specification

## 1. Design Principles
- **Zero silent coercions**: no implicit numeric widening, no `Deref` coercion chains, no `as` truncation casts (use explicit `.to_u64()` / `.to_i64()`), no glob shadowing.
- **No textual macros**: hygienic AST-level `comptime` and `@derive` only (closes Rattle macro hygiene bugs).
- **No silent pattern shadowing**: uppercase identifiers or constants inside patterns are hard errors (`E_PATTERN_SHADOWS_CONST`, `E_UPPERCASE_PATTERN_BINDING`).
- **One syntax for code & proofs**: contracts live in ASCII Miter expressions; no separate proof language.

## 2. Core Grammar (EBNF excerpt)
```ebnf
Program   := (Attr* ('pure'|'total')? (Const | Struct | Enum | Service | Fn))*
Attr      := ('@' | '#[') ('tier' '(' Tier ')' | 'pure' | 'total') ']'?
Tier      := 'safe' | 'proved_bounds' | 'tested' | 'contracted' | 'sealed'
Fn        := 'fn' Ident '(' Params? ')' ('->' Type)? Clauses Block
Clauses   := ('needs' NameSet | 'fails' NameSet | 'requires' '{' Expr '}' | 'ensures' '{' Expr '}')*
Param     := ('mut' | 'move' | 'view')? Ident ':' Type
NameSet   := '{' QualIdent (',' QualIdent)* ','? '}'
Stmt      := 'let' 'mut'? Ident (':' Type)? '=' Expr
           | Place '=' Expr
           | 'return' Expr?
           | 'fail' Ident
           | 'provide' NameSet Block
           | Expr
```

## 3. Verification Tiers (Monotonic Assurance)
| Tier | Guarantee | Required Checks | Runtime Overhead |
|---|---|---|---|
| `safe` | Memory-safe, race-free, explicit effects | Types + Ownership + Effects | Bounds & overflow checks where unproved |
| `proved_bounds` | Auto-elided proven bounds/div/overflow | + Zero-SMT interval/DBM abstract domain | Zero on proved sites |
| `tested` | Property-based + deterministic fiber sim | + Seeded shrinking & `Tasks.Deterministic` | Zero in release |
| `contracted` | Verified `requires`/`ensures`/`decreases` | + Modular contract checker + pure tactics | Zero on proved sites |
| `sealed` | End-to-end proof to ISA + resource bounds | + Minimal kernel (`miter-kernel`) + verified O3 + stack/heap bounds | Zero checks + strongest alias/no-wrap IR |

A function at tier `T` may not depend on code below tier `T` unless crossing an explicit `trust_boundary` recorded in the **Assurance Manifest**.

## 4. Ownership Calculus (`Miter-Own`)
- Modes: `read` (default immutable borrow), `mut` (exclusive mutable borrow, per-field conflict tracking), `move` (ownership transfer), `view` (explicit provenance-tracked read slice).
- **Interprocedural Sink Rule**: Any parameter flowing into a `mut` container (`out.push(a)`, `m.insert(k, a)`) marks that parameter index as a `sink`. Callers MUST transfer ownership (`move` or freshly constructed owner); passing a `read`/`view`/`mut` borrow is rejected (`E_STORE_BORROWED_IN_SINK`).
- **Move-Invalidation Rule**: Moving a non-`Copy` binding into a sink invalidates subsequent reads/mutations until reassignment (`E_USE_AFTER_MOVE`).
- **Last-Use Origin Rule**: View holders lock their origin places only until their last syntactic/CFG use; mutating or reassigning a lender while any holder remains live is rejected (`E_LIVE_VIEW_REASSIGN`, `E_LIVE_VIEW_MUTATE`).

## 5. Unified Effect & Capability Row
- `pure`: forbids `needs` (ambient capabilities / IO).
- `total`: implies `pure`, forbids `fails`, panics, and non-termination (`decreases` required on loops/recursion in v1.0).
- `needs { S }`: required capability row; resolved statically at compile time via `provide { Layer }` (zero vtable overhead in release). Test substitution (e.g., `MemFs` for `Fs`) is verified type-safe.
- `fails { E }`: structural error row; unhandled failures are rejected (`E_UNHANDLED_FAILURE`, `E_UNDECLARED_FAILURE`).
- `sealed` functions cannot hold ambient IO `needs` directly (`E_SEALED_UNCONFINED_IO`).

## 6. Content-Addressed Cache Soundness
Every cache key is a full 256-bit digest over length-framed, domain-tagged tuples:
`H(tag=1 || "miter.check.v1", tag=2 || compiler_id, tag=3 || target_triple, tag=4 || mode_and_flags, tag=5 || canonical_source_and_deps)`
- No `stat` timestamps used as truth.
- No truncated hashes.
- Atomic temp-file + rename commits.
- Changing any compiler version, flag, target, or axiom invalidates dependent verdicts automatically.

## 7. Assurance Manifest (`miter.assurance.v2`)
Emitted by `miterc audit` (and planned as an embedded ELF `.note.miter` / WASM custom section), declaring `query_key`, backend identity/seal status, `total_index_sites`, `elided_bounds_checks`, `proved_div_sites`, `no_wrap_sites`, `non_neg_mod_sites`, `proved_ensures`, `axioms`, and per-function `(tier, pure, total, no_wrap_proved, overflow_wrap, needs, fails)`.
