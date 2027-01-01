#![allow(dead_code)]
use crate::lexer::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum VerifyTier {
    Safe = 0,
    ProvedBounds = 1,
    Tested = 2,
    Contracted = 3,
    Sealed = 4,
}

impl VerifyTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            VerifyTier::Safe => "safe",
            VerifyTier::ProvedBounds => "proved_bounds",
            VerifyTier::Tested => "tested",
            VerifyTier::Contracted => "contracted",
            VerifyTier::Sealed => "sealed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeExpr {
    I64,
    U64,
    F64,
    Bool,
    Str,
    Unit,
    Slice(Box<TypeExpr>),
    Vec(Box<TypeExpr>),
    Secret(Box<TypeExpr>),
    Named(String),
}

impl TypeExpr {
    pub fn is_copy(&self) -> bool {
        matches!(self, TypeExpr::I64 | TypeExpr::U64 | TypeExpr::F64 | TypeExpr::Bool | TypeExpr::Unit)
            || matches!(self, TypeExpr::Secret(inner) if inner.is_copy())
    }

    pub fn is_secret(&self) -> bool {
        matches!(self, TypeExpr::Secret(_))
    }

    pub fn is_f64(&self) -> bool {
        matches!(self, TypeExpr::F64) || matches!(self, TypeExpr::Secret(inner) if inner.is_f64())
    }

    pub fn display(&self) -> String {
        match self {
            TypeExpr::I64 => "i64".into(),
            TypeExpr::U64 => "u64".into(),
            TypeExpr::F64 => "f64".into(),
            TypeExpr::Bool => "bool".into(),
            TypeExpr::Str => "str".into(),
            TypeExpr::Unit => "()".into(),
            TypeExpr::Slice(t) => format!("[{}]", t.display()),
            TypeExpr::Vec(t) => format!("Vec<{}>", t.display()),
            TypeExpr::Secret(t) => format!("Secret<{}>", t.display()),
            TypeExpr::Named(n) => n.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamMode {
    Read,
    Mut,
    Move,
    View,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub mode: ParamMode,
    pub name: String,
    pub ty: TypeExpr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ConstDecl {
    pub name: String,
    pub ty: TypeExpr,
    pub value: i128,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct StructField {
    pub name: String,
    pub ty: TypeExpr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct StructDecl {
    pub name: String,
    pub fields: Vec<StructField>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub name: String,
    pub variants: Vec<(String, Option<TypeExpr>)>, // (variant_name, payload_type)
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ServiceDecl {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ExternFnDecl {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: TypeExpr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct FnDecl {
    pub name: String,
    pub tier: VerifyTier,
    pub is_pure: bool,
    pub is_total: bool,
    pub is_constant_time: bool,
    pub is_no_alloc: bool,
    pub overflow_wrap: bool,
    pub is_test: bool,
    pub is_property: bool,
    pub params: Vec<Param>,
    pub ret: TypeExpr,
    pub needs: Vec<String>,
    pub fails: Vec<String>,
    pub requires: Vec<Expr>,
    pub ensures: Vec<Expr>,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Let {
        name: String,
        is_mut: bool,
        ty: Option<TypeExpr>,
        value: Expr,
        span: Span,
    },
    Assign {
        target: AssignTarget,
        value: Expr,
        span: Span,
    },
    Return {
        value: Option<Expr>,
        span: Span,
    },
    Fail {
        err_name: String,
        span: Span,
    },
    Provide {
        services: Vec<String>,
        body: Block,
        span: Span,
    },
    Expr {
        expr: Expr,
        span: Span,
    },
}

#[derive(Debug, Clone)]
pub enum AssignTarget {
    Var(String),
    Field(String, String),
    Index(String, Box<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Shl,
    Shr,
    BitAnd,
    BitOr,
    BitXor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Debug, Clone)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub body: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum Pattern {
    Wildcard,
    Variant { enum_name: Option<String>, name: String, binding: Option<String> },
    IntLit(i128),
    BoolLit(bool),
    Ident(String),
}

#[derive(Debug, Clone)]
pub struct CallArg {
    pub mode: Option<ParamMode>,
    pub expr: Expr,
}

#[derive(Debug, Clone)]
pub enum Expr {
    Int(i128, Span),
    Float(String, Span),
    Bool(bool, Span),
    Str(String, Span),
    Var(String, Span),
    Move(Box<Expr>, Span),
    View(Box<Expr>, Span),
    ArrayLit(Vec<Expr>, Span),
    StructLit {
        name: String,
        fields: Vec<(String, Expr)>,
        span: Span,
    },
    EnumVariant {
        enum_name: Option<String>,
        variant: String,
        payload: Option<Box<Expr>>,
        span: Span,
    },
    Field {
        obj: Box<Expr>,
        field: String,
        span: Span,
    },
    Index {
        obj: Box<Expr>,
        idx: Box<Expr>,
        span: Span,
    },
    SliceRange {
        obj: Box<Expr>,
        start: Box<Expr>,
        end: Box<Expr>,
        span: Span,
    },
    Len {
        obj: Box<Expr>,
        span: Span,
    },
    Call {
        callee: String,
        args: Vec<CallArg>,
        span: Span,
    },
    MethodCall {
        receiver: Box<Expr>,
        method: String,
        args: Vec<CallArg>,
        span: Span,
    },
    Bin {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
        span: Span,
    },
    Un {
        op: UnOp,
        expr: Box<Expr>,
        span: Span,
    },
    If {
        cond: Box<Expr>,
        then_blk: Block,
        else_blk: Option<Block>,
        span: Span,
    },
    While {
        cond: Box<Expr>,
        decreases: Option<Box<Expr>>,
        body: Block,
        span: Span,
    },
    ForRange {
        var: String,
        start: Box<Expr>,
        end: Box<Expr>,
        body: Block,
        span: Span,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
        span: Span,
    },
    Try {
        body: Block,
        catch_body: Option<Block>,
        span: Span,
    },
    Block(Block, Span),
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Int(_, s)
            | Expr::Float(_, s)
            | Expr::Bool(_, s)
            | Expr::Str(_, s)
            | Expr::Var(_, s)
            | Expr::Move(_, s)
            | Expr::View(_, s)
            | Expr::ArrayLit(_, s)
            | Expr::StructLit { span: s, .. }
            | Expr::EnumVariant { span: s, .. }
            | Expr::Field { span: s, .. }
            | Expr::Index { span: s, .. }
            | Expr::SliceRange { span: s, .. }
            | Expr::Len { span: s, .. }
            | Expr::Call { span: s, .. }
            | Expr::MethodCall { span: s, .. }
            | Expr::Bin { span: s, .. }
            | Expr::Un { span: s, .. }
            | Expr::If { span: s, .. }
            | Expr::While { span: s, .. }
            | Expr::ForRange { span: s, .. }
            | Expr::Match { span: s, .. }
            | Expr::Try { span: s, .. }
            | Expr::Block(_, s) => *s,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Program {
    pub imports: Vec<String>,
    pub consts: Vec<ConstDecl>,
    pub structs: Vec<StructDecl>,
    pub enums: Vec<EnumDecl>,
    pub services: Vec<ServiceDecl>,
    pub externs: Vec<ExternFnDecl>,
    pub funcs: Vec<FnDecl>,
}
