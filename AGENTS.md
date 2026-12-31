# AGENTS.md — Working with Miter

- Read `SPEC.md` and `skills/miter/SKILL.md` before writing `.mtr` code.
- Always run `./target/miterc check <file.mtr> --format json` to obtain structured diagnostic codes, spans, and `fix_hint` patches.
- Never suppress soundness errors: fix the ownership mode (`move`/`view`/`mut`), capability declaration (`needs`/`provide`), error row (`fails`), or proof guard (`requires`/bounds check).
- Run `./target/miterc audit <file.mtr>` before declaring a `sealed` or `contracted` task complete; verify `"axioms": []` and zero unintended ambient `needs`.
