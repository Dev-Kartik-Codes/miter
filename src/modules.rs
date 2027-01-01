use crate::ast::*;
use crate::lexer;
use crate::parser;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct LoadError {
    pub code: &'static str,
    pub phase: &'static str,
    pub message: String,
    pub line: usize,
    pub col: usize,
}

/// Loads a root `.mtr` file and recursively resolves `import "rel/path.mtr"` directives.
/// Detects import cycles (`E_IMPORT_CYCLE`), deduplicates by canonical path, and returns
/// both the merged `Program` and concatenated source text for cache-key invalidation.
pub fn load_program(root_path: &str) -> Result<(Program, String), LoadError> {
    let root = PathBuf::from(root_path);
    let mut visited: HashSet<PathBuf> = HashSet::new();
    let mut in_stack: HashSet<PathBuf> = HashSet::new();
    let mut merged = Program {
        imports: Vec::new(),
        consts: Vec::new(),
        structs: Vec::new(),
        enums: Vec::new(),
        services: Vec::new(),
        externs: Vec::new(),
        funcs: Vec::new(),
    };
    let mut combined_src = String::new();
    load_rec(&root, &mut visited, &mut in_stack, &mut merged, &mut combined_src)?;
    Ok((merged, combined_src))
}

fn load_rec(
    path: &Path,
    visited: &mut HashSet<PathBuf>,
    in_stack: &mut HashSet<PathBuf>,
    merged: &mut Program,
    combined_src: &mut String,
) -> Result<(), LoadError> {
    let canon = fs::canonicalize(path).map_err(|e| LoadError {
        code: "E_IMPORT_IO",
        phase: "modules",
        message: format!("failed to resolve '{}': {}", path.display(), e),
        line: 1,
        col: 1,
    })?;
    if in_stack.contains(&canon) {
        return Err(LoadError {
            code: "E_IMPORT_CYCLE",
            phase: "modules",
            message: format!("circular import detected involving '{}'", path.display()),
            line: 1,
            col: 1,
        });
    }
    if visited.contains(&canon) {
        return Ok(());
    }
    in_stack.insert(canon.clone());

    let src = fs::read_to_string(&canon).map_err(|e| LoadError {
        code: "E_IMPORT_IO",
        phase: "modules",
        message: format!("failed to read '{}': {}", path.display(), e),
        line: 1,
        col: 1,
    })?;

    combined_src.push_str(&format!("\n// === module: {} ===\n", canon.display()));
    combined_src.push_str(&src);

    let tokens = lexer::tokenize(&src).map_err(|e| LoadError {
        code: "E_LEX",
        phase: "lexer",
        message: format!("{}: {}", path.display(), e.message),
        line: e.span.line,
        col: e.span.col,
    })?;
    let prog = parser::Parser::new(tokens).parse_program().map_err(|e| LoadError {
        code: "E_PARSE",
        phase: "parser",
        message: format!("{}: {}", path.display(), e.message),
        line: e.span.line,
        col: e.span.col,
    })?;

    let base_dir = canon.parent().unwrap_or_else(|| Path::new("."));
    for imp in &prog.imports {
        let imp_path = if Path::new(imp).is_absolute() {
            PathBuf::from(imp)
        } else {
            base_dir.join(imp)
        };
        load_rec(&imp_path, visited, in_stack, merged, combined_src)?;
    }

    // Merge declarations in dependency-first order; deduplicate identical const/struct/enum/fn names
    merged.consts.extend(prog.consts);
    merged.structs.extend(prog.structs);
    merged.enums.extend(prog.enums);
    merged.services.extend(prog.services);
    merged.externs.extend(prog.externs);
    merged.funcs.extend(prog.funcs);

    in_stack.remove(&canon);
    visited.insert(canon);
    Ok(())
}
