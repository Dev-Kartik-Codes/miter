use crate::ast::*;
use crate::lexer::{Span, Token, TokenKind};

#[derive(Debug, Clone)]
pub struct ParseError {
    pub message: String,
    pub span: Span,
}

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_at(&self, offset: usize) -> &Token {
        &self.tokens[(self.pos + offset).min(self.tokens.len() - 1)]
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek().kind, TokenKind::Newline | TokenKind::Semicolon) {
            self.pos += 1;
        }
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if !matches!(tok.kind, TokenKind::Eof) {
            self.pos += 1;
        }
        tok
    }

    fn expect(&mut self, expected: &TokenKind) -> Result<Token, ParseError> {
        let tok = self.peek().clone();
        if &tok.kind == expected {
            self.pos += 1;
            Ok(tok)
        } else {
            Err(ParseError {
                message: format!("expected {:?}, found {:?}", expected, tok.kind),
                span: tok.span,
            })
        }
    }

    fn expect_ident(&mut self) -> Result<(String, Span), ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Ident(s) => {
                self.pos += 1;
                Ok((s, tok.span))
            }
            _ => Err(ParseError {
                message: format!("expected identifier, found {:?}", tok.kind),
                span: tok.span,
            }),
        }
    }

    pub fn parse_program(&mut self) -> Result<Program, ParseError> {
        let mut imports = Vec::new();
        let mut consts = Vec::new();
        let mut structs = Vec::new();
        let mut enums = Vec::new();
        let mut services = Vec::new();
        let mut externs = Vec::new();
        let mut funcs = Vec::new();

        self.skip_newlines();
        while !matches!(self.peek().kind, TokenKind::Eof) {
            if matches!(self.peek().kind, TokenKind::Import) {
                self.advance();
                let tok = self.advance();
                match tok.kind {
                    TokenKind::Str(p) => imports.push(p),
                    other => {
                        return Err(ParseError {
                            message: format!("expected import path string, found {:?}", other),
                            span: tok.span,
                        });
                    }
                }
                self.skip_newlines();
                continue;
            }
            if matches!(self.peek().kind, TokenKind::Extern) {
                externs.push(self.parse_extern_fn()?);
                self.skip_newlines();
                continue;
            }

            let mut tier = VerifyTier::Safe;
            let mut is_pure = false;
            let mut is_total = false;
            let mut is_constant_time = false;
            let mut is_no_alloc = false;
            let mut overflow_wrap = false;
            let mut is_test = false;
            let mut is_property = false;

            while matches!(self.peek().kind, TokenKind::At | TokenKind::Hash) {
                let is_hash = matches!(self.peek().kind, TokenKind::Hash);
                self.advance();
                if is_hash {
                    self.expect(&TokenKind::LBracket)?;
                }
                let (attr, sp) = match self.peek().kind.clone() {
                    TokenKind::Pure => { let s = self.advance().span; ("pure".to_string(), s) }
                    TokenKind::Total => { let s = self.advance().span; ("total".to_string(), s) }
                    _ => self.expect_ident()?,
                };
                match attr.as_str() {
                    "tier" => {
                        self.expect(&TokenKind::LParen)?;
                        let (val, vsp) = self.expect_ident()?;
                        tier = match val.as_str() {
                            "safe" => VerifyTier::Safe,
                            "proved_bounds" => VerifyTier::ProvedBounds,
                            "tested" => VerifyTier::Tested,
                            "contracted" => VerifyTier::Contracted,
                            "sealed" => VerifyTier::Sealed,
                            _ => {
                                return Err(ParseError {
                                    message: format!("unknown verification tier '{}'", val),
                                    span: vsp,
                                });
                            }
                        };
                        self.expect(&TokenKind::RParen)?;
                    }
                    "overflow" => {
                        self.expect(&TokenKind::LParen)?;
                        let (val, vsp) = self.expect_ident()?;
                        match val.as_str() {
                            "wrap" => overflow_wrap = true,
                            "trap" => overflow_wrap = false,
                            _ => {
                                return Err(ParseError {
                                    message: format!("unknown overflow mode '{}' (expected 'wrap' or 'trap')", val),
                                    span: vsp,
                                });
                            }
                        }
                        self.expect(&TokenKind::RParen)?;
                    }
                    "pure" => is_pure = true,
                    "total" => {
                        is_total = true;
                        is_pure = true;
                    }
                    "constant_time" => is_constant_time = true,
                    "no_alloc" => is_no_alloc = true,
                    "test" => is_test = true,
                    "property" => is_property = true,
                    _ => {
                        return Err(ParseError {
                            message: format!("unknown attribute '{}'", attr),
                            span: sp,
                        });
                    }
                }
                if is_hash {
                    self.expect(&TokenKind::RBracket)?;
                }
                self.skip_newlines();
            }

            if matches!(self.peek().kind, TokenKind::Pure) {
                is_pure = true;
                self.advance();
            }
            if matches!(self.peek().kind, TokenKind::Total) {
                is_total = true;
                is_pure = true;
                self.advance();
            }

            match self.peek().kind.clone() {
                TokenKind::Const => consts.push(self.parse_const()?),
                TokenKind::Struct => structs.push(self.parse_struct()?),
                TokenKind::Enum => enums.push(self.parse_enum()?),
                TokenKind::Service => services.push(self.parse_service()?),
                TokenKind::Fn => funcs.push(self.parse_fn(tier, is_pure, is_total, is_constant_time, is_no_alloc, overflow_wrap, is_test, is_property)?),
                other => {
                    return Err(ParseError {
                        message: format!("unexpected top-level token {:?}", other),
                        span: self.peek().span,
                    });
                }
            }
            self.skip_newlines();
        }

        Ok(Program {
            imports,
            consts,
            structs,
            enums,
            services,
            externs,
            funcs,
        })
    }

    fn parse_extern_fn(&mut self) -> Result<ExternFnDecl, ParseError> {
        let sp = self.expect(&TokenKind::Extern)?.span;
        if let TokenKind::Str(abi) = self.peek().kind.clone() {
            if abi != "C" {
                return Err(ParseError {
                    message: format!("unsupported extern ABI '{}', expected \"C\"", abi),
                    span: self.peek().span,
                });
            }
            self.advance();
        }
        self.expect(&TokenKind::Fn)?;
        let (name, _) = self.expect_ident()?;
        self.expect(&TokenKind::LParen)?;
        let mut params = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
            let psp = self.peek().span;
            let (pname, _) = self.expect_ident()?;
            self.expect(&TokenKind::Colon)?;
            let pty = self.parse_type()?;
            params.push(Param { mode: ParamMode::Read, name: pname, ty: pty, span: psp });
            if matches!(self.peek().kind, TokenKind::Comma) {
                self.advance();
            }
        }
        self.expect(&TokenKind::RParen)?;
        let ret = if matches!(self.peek().kind, TokenKind::Arrow) {
            self.advance();
            self.parse_type()?
        } else {
            TypeExpr::Unit
        };
        Ok(ExternFnDecl { name, params, ret, span: sp })
    }

    fn parse_const(&mut self) -> Result<ConstDecl, ParseError> {
        let sp = self.expect(&TokenKind::Const)?.span;
        let (name, _) = self.expect_ident()?;
        self.expect(&TokenKind::Colon)?;
        let ty = self.parse_type()?;
        self.expect(&TokenKind::Eq)?;
        let neg = if matches!(self.peek().kind, TokenKind::Minus) {
            self.advance();
            true
        } else {
            false
        };
        let tok = self.advance();
        let val = match tok.kind {
            TokenKind::Int(n) => if neg { -n } else { n },
            _ => {
                return Err(ParseError {
                    message: "expected integer constant value".into(),
                    span: tok.span,
                });
            }
        };
        Ok(ConstDecl { name, ty, value: val, span: sp })
    }

    fn parse_struct(&mut self) -> Result<StructDecl, ParseError> {
        let sp = self.expect(&TokenKind::Struct)?.span;
        let (name, _) = self.expect_ident()?;
        self.expect(&TokenKind::LBrace)?;
        self.skip_newlines();
        let mut fields = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let (fname, fsp) = self.expect_ident()?;
            self.expect(&TokenKind::Colon)?;
            let fty = self.parse_type()?;
            fields.push(StructField { name: fname, ty: fty, span: fsp });
            if matches!(self.peek().kind, TokenKind::Comma) {
                self.advance();
            }
            self.skip_newlines();
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(StructDecl { name, fields, span: sp })
    }

    fn parse_enum(&mut self) -> Result<EnumDecl, ParseError> {
        let sp = self.expect(&TokenKind::Enum)?.span;
        let (name, _) = self.expect_ident()?;
        self.expect(&TokenKind::LBrace)?;
        self.skip_newlines();
        let mut variants = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let (vname, _) = self.expect_ident()?;
            let mut payload_ty = None;
            if matches!(self.peek().kind, TokenKind::LParen) {
                self.advance();
                if !matches!(self.peek().kind, TokenKind::RParen) {
                    payload_ty = Some(self.parse_type()?);
                }
                self.expect(&TokenKind::RParen)?;
            }
            variants.push((vname, payload_ty));
            if matches!(self.peek().kind, TokenKind::Comma) {
                self.advance();
            }
            self.skip_newlines();
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(EnumDecl { name, variants, span: sp })
    }

    fn parse_service(&mut self) -> Result<ServiceDecl, ParseError> {
        let sp = self.expect(&TokenKind::Service)?.span;
        let (name, _) = self.expect_ident()?;
        if matches!(self.peek().kind, TokenKind::LBrace) {
            self.advance();
            self.skip_newlines();
            while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                self.advance();
            }
            self.expect(&TokenKind::RBrace)?;
        }
        Ok(ServiceDecl { name, span: sp })
    }

    fn parse_type(&mut self) -> Result<TypeExpr, ParseError> {
        match self.peek().kind.clone() {
            TokenKind::View => {
                self.advance();
                self.parse_type()
            }
            TokenKind::LBracket => {
                self.advance();
                let inner = self.parse_type()?;
                self.expect(&TokenKind::RBracket)?;
                Ok(TypeExpr::Slice(Box::new(inner)))
            }
            TokenKind::LParen => {
                self.advance();
                self.expect(&TokenKind::RParen)?;
                Ok(TypeExpr::Unit)
            }
            TokenKind::Ident(s) => {
                self.advance();
                match s.as_str() {
                    "i64" => Ok(TypeExpr::I64),
                    "u64" => Ok(TypeExpr::U64),
                    "f64" => Ok(TypeExpr::F64),
                    "bool" => Ok(TypeExpr::Bool),
                    "str" => Ok(TypeExpr::Str),
                    "Vec" => {
                        self.expect(&TokenKind::Lt)?;
                        let inner = self.parse_type()?;
                        self.expect_gt_type()?;
                        Ok(TypeExpr::Vec(Box::new(inner)))
                    }
                    "Secret" => {
                        self.expect(&TokenKind::Lt)?;
                        let inner = self.parse_type()?;
                        self.expect_gt_type()?;
                        Ok(TypeExpr::Secret(Box::new(inner)))
                    }
                    _ => Ok(TypeExpr::Named(s)),
                }
            }
            other => Err(ParseError {
                message: format!("expected type expression, found {:?}", other),
                span: self.peek().span,
            }),
        }
    }

    fn expect_gt_type(&mut self) -> Result<Token, ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Gt => {
                self.pos += 1;
                Ok(tok)
            }
            TokenKind::Shr => {
                // Split `>>` into two `>` tokens so nested generics like `Vec<Vec<i64>>` parse cleanly.
                let idx = self.pos.min(self.tokens.len() - 1);
                self.tokens[idx].kind = TokenKind::Gt;
                self.tokens[idx].span.col += 1;
                Ok(tok)
            }
            other => Err(ParseError {
                message: format!("expected Gt, found {:?}", other),
                span: tok.span,
            }),
        }
    }

    fn parse_name_list(&mut self) -> Result<Vec<String>, ParseError> {
        self.expect(&TokenKind::LBrace)?;
        self.skip_newlines();
        let mut names = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let (mut n, _) = self.expect_ident()?;
            while matches!(self.peek().kind, TokenKind::Dot) {
                self.advance();
                let (part, _) = self.expect_ident()?;
                n.push('.');
                n.push_str(&part);
            }
            names.push(n);
            if matches!(self.peek().kind, TokenKind::Comma) {
                self.advance();
            }
            self.skip_newlines();
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(names)
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_fn(
        &mut self,
        tier: VerifyTier,
        is_pure: bool,
        is_total: bool,
        is_constant_time: bool,
        is_no_alloc: bool,
        overflow_wrap: bool,
        is_test: bool,
        is_property: bool,
    ) -> Result<FnDecl, ParseError> {
        let sp = self.expect(&TokenKind::Fn)?.span;
        let (name, _) = self.expect_ident()?;
        self.expect(&TokenKind::LParen)?;
        let mut params = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
            let psp = self.peek().span;
            let mode = match self.peek().kind {
                TokenKind::Mut => { self.advance(); ParamMode::Mut }
                TokenKind::Move => { self.advance(); ParamMode::Move }
                TokenKind::View => { self.advance(); ParamMode::View }
                _ => ParamMode::Read,
            };
            let (pname, _) = self.expect_ident()?;
            self.expect(&TokenKind::Colon)?;
            let pty = self.parse_type()?;
            params.push(Param { mode, name: pname, ty: pty, span: psp });
            if matches!(self.peek().kind, TokenKind::Comma) {
                self.advance();
            }
        }
        self.expect(&TokenKind::RParen)?;
        let ret = if matches!(self.peek().kind, TokenKind::Arrow) {
            self.advance();
            self.parse_type()?
        } else {
            TypeExpr::Unit
        };

        let mut needs = Vec::new();
        let mut fails = Vec::new();
        let mut requires = Vec::new();
        let mut ensures = Vec::new();

        self.skip_newlines();
        loop {
            match self.peek().kind {
                TokenKind::Needs => {
                    self.advance();
                    needs.extend(self.parse_name_list()?);
                }
                TokenKind::Fails => {
                    self.advance();
                    fails.extend(self.parse_name_list()?);
                }
                TokenKind::Requires => {
                    self.advance();
                    self.expect(&TokenKind::LBrace)?;
                    self.skip_newlines();
                    requires.push(self.parse_expr()?);
                    self.skip_newlines();
                    self.expect(&TokenKind::RBrace)?;
                }
                TokenKind::Ensures => {
                    self.advance();
                    self.expect(&TokenKind::LBrace)?;
                    self.skip_newlines();
                    ensures.push(self.parse_expr()?);
                    self.skip_newlines();
                    self.expect(&TokenKind::RBrace)?;
                }
                _ => break,
            }
            self.skip_newlines();
        }

        let body = self.parse_block()?;
        Ok(FnDecl {
            name,
            tier,
            is_pure,
            is_total,
            is_constant_time,
            is_no_alloc,
            overflow_wrap,
            is_test,
            is_property,
            params,
            ret,
            needs,
            fails,
            requires,
            ensures,
            body,
            span: sp,
        })
    }

    fn parse_block(&mut self) -> Result<Block, ParseError> {
        self.expect(&TokenKind::LBrace)?;
        self.skip_newlines();
        let mut stmts = Vec::new();
        let mut tail = None;

        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let sp = self.peek().span;
            match self.peek().kind.clone() {
                TokenKind::Let => {
                    self.advance();
                    let is_mut = if matches!(self.peek().kind, TokenKind::Mut) {
                        self.advance();
                        true
                    } else {
                        false
                    };
                    let (name, _) = self.expect_ident()?;
                    let ty = if matches!(self.peek().kind, TokenKind::Colon) {
                        self.advance();
                        Some(self.parse_type()?)
                    } else {
                        None
                    };
                    self.expect(&TokenKind::Eq)?;
                    let value = self.parse_expr()?;
                    stmts.push(Stmt::Let { name, is_mut, ty, value, span: sp });
                }
                TokenKind::Return => {
                    self.advance();
                    let value = if matches!(self.peek().kind, TokenKind::Newline | TokenKind::Semicolon | TokenKind::RBrace) {
                        None
                    } else {
                        Some(self.parse_expr()?)
                    };
                    stmts.push(Stmt::Return { value, span: sp });
                }
                TokenKind::Fail => {
                    self.advance();
                    let (err_name, _) = self.expect_ident()?;
                    stmts.push(Stmt::Fail { err_name, span: sp });
                }
                TokenKind::Provide => {
                    self.advance();
                    let services = self.parse_name_list()?;
                    self.skip_newlines();
                    let body = self.parse_block()?;
                    stmts.push(Stmt::Provide { services, body, span: sp });
                }
                _ => {
                    // Look ahead for simple assignment: x = ..., x.f = ..., x[i] = ...
                    if let Some(stmt) = self.try_parse_assign()? {
                        stmts.push(stmt);
                    } else {
                        let expr = self.parse_expr()?;
                        self.skip_newlines();
                        if matches!(self.peek().kind, TokenKind::RBrace) {
                            tail = Some(Box::new(expr));
                            break;
                        }
                        stmts.push(Stmt::Expr { expr, span: sp });
                    }
                }
            }
            self.skip_newlines();
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(Block { stmts, tail })
    }

    fn try_parse_assign(&mut self) -> Result<Option<Stmt>, ParseError> {
        let save = self.pos;
        let sp = self.peek().span;
        if let TokenKind::Ident(var) = self.peek().kind.clone() {
            if matches!(self.peek_at(1).kind, TokenKind::Eq) {
                self.advance();
                self.advance();
                let value = self.parse_expr()?;
                return Ok(Some(Stmt::Assign {
                    target: AssignTarget::Var(var),
                    value,
                    span: sp,
                }));
            }
            if matches!(self.peek_at(1).kind, TokenKind::Dot) {
                if let TokenKind::Ident(field) = self.peek_at(2).kind.clone() {
                    if matches!(self.peek_at(3).kind, TokenKind::Eq) {
                        self.advance();
                        self.advance();
                        self.advance();
                        self.advance();
                        let value = self.parse_expr()?;
                        return Ok(Some(Stmt::Assign {
                            target: AssignTarget::Field(var, field),
                            value,
                            span: sp,
                        }));
                    }
                }
            }
            if matches!(self.peek_at(1).kind, TokenKind::LBracket) {
                self.advance();
                self.advance();
                let idx = self.parse_expr()?;
                if matches!(self.peek().kind, TokenKind::RBracket)
                    && matches!(self.peek_at(1).kind, TokenKind::Eq)
                {
                    self.advance();
                    self.advance();
                    let value = self.parse_expr()?;
                    return Ok(Some(Stmt::Assign {
                        target: AssignTarget::Index(var, Box::new(idx)),
                        value,
                        span: sp,
                    }));
                } else {
                    self.pos = save;
                    return Ok(None);
                }
            }
        }
        self.pos = save;
        Ok(None)
    }

    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        self.parse_bp(0)
    }

    fn infix_bp(kind: &TokenKind) -> Option<(u8, u8, BinOp)> {
        match kind {
            TokenKind::PipePipe => Some((1, 2, BinOp::Or)),
            TokenKind::AmpAmp => Some((3, 4, BinOp::And)),
            TokenKind::Pipe => Some((4, 5, BinOp::BitOr)),
            TokenKind::Caret => Some((5, 6, BinOp::BitXor)),
            TokenKind::Amp => Some((6, 7, BinOp::BitAnd)),
            TokenKind::EqEq => Some((7, 8, BinOp::Eq)),
            TokenKind::NotEq => Some((7, 8, BinOp::Ne)),
            TokenKind::Lt => Some((9, 10, BinOp::Lt)),
            TokenKind::LtEq => Some((9, 10, BinOp::Le)),
            TokenKind::Gt => Some((9, 10, BinOp::Gt)),
            TokenKind::GtEq => Some((9, 10, BinOp::Ge)),
            TokenKind::Shl => Some((10, 11, BinOp::Shl)),
            TokenKind::Shr => Some((10, 11, BinOp::Shr)),
            TokenKind::Plus => Some((11, 12, BinOp::Add)),
            TokenKind::Minus => Some((11, 12, BinOp::Sub)),
            TokenKind::Star => Some((13, 14, BinOp::Mul)),
            TokenKind::Slash => Some((13, 14, BinOp::Div)),
            TokenKind::Percent => Some((13, 14, BinOp::Mod)),
            _ => None,
        }
    }

    fn parse_bp(&mut self, min_bp: u8) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_unary()?;
        loop {
            let tok = self.peek().clone();
            if let Some((l_bp, r_bp, op)) = Self::infix_bp(&tok.kind) {
                if l_bp < min_bp {
                    break;
                }
                self.advance();
                let rhs = self.parse_bp(r_bp)?;
                lhs = Expr::Bin {
                    op,
                    left: Box::new(lhs),
                    right: Box::new(rhs),
                    span: tok.span,
                };
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, ParseError> {
        let sp = self.peek().span;
        match self.peek().kind {
            TokenKind::Minus => {
                self.advance();
                let e = self.parse_unary()?;
                Ok(Expr::Un { op: UnOp::Neg, expr: Box::new(e), span: sp })
            }
            TokenKind::Bang => {
                self.advance();
                let e = self.parse_unary()?;
                Ok(Expr::Un { op: UnOp::Not, expr: Box::new(e), span: sp })
            }
            TokenKind::Move => {
                self.advance();
                let e = self.parse_postfix()?;
                Ok(Expr::Move(Box::new(e), sp))
            }
            TokenKind::View => {
                self.advance();
                let e = self.parse_postfix()?;
                Ok(Expr::View(Box::new(e), sp))
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_call_args(&mut self) -> Result<Vec<CallArg>, ParseError> {
        self.expect(&TokenKind::LParen)?;
        let mut args = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
            let mode = match self.peek().kind {
                TokenKind::Mut => { self.advance(); Some(ParamMode::Mut) }
                TokenKind::Move => { self.advance(); Some(ParamMode::Move) }
                TokenKind::View => { self.advance(); Some(ParamMode::View) }
                _ => None,
            };
            let expr = self.parse_expr()?;
            args.push(CallArg { mode, expr });
            if matches!(self.peek().kind, TokenKind::Comma) {
                self.advance();
            }
        }
        self.expect(&TokenKind::RParen)?;
        Ok(args)
    }

    fn parse_postfix(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_primary()?;
        loop {
            let sp = self.peek().span;
            match self.peek().kind.clone() {
                TokenKind::LBracket => {
                    self.advance();
                    let first = self.parse_expr()?;
                    if matches!(self.peek().kind, TokenKind::DotDot) {
                        self.advance();
                        let end = self.parse_expr()?;
                        self.expect(&TokenKind::RBracket)?;
                        expr = Expr::SliceRange {
                            obj: Box::new(expr),
                            start: Box::new(first),
                            end: Box::new(end),
                            span: sp,
                        };
                    } else {
                        self.expect(&TokenKind::RBracket)?;
                        expr = Expr::Index {
                            obj: Box::new(expr),
                            idx: Box::new(first),
                            span: sp,
                        };
                    }
                }
                TokenKind::Dot => {
                    self.advance();
                    let (field, fsp) = self.expect_ident()?;
                    if matches!(self.peek().kind, TokenKind::LParen) {
                        if field == "len" && matches!(self.peek_at(1).kind, TokenKind::RParen) {
                            self.advance();
                            self.advance();
                            expr = Expr::Len { obj: Box::new(expr), span: fsp };
                        } else {
                            let args = self.parse_call_args()?;
                            expr = Expr::MethodCall {
                                receiver: Box::new(expr),
                                method: field,
                                args,
                                span: fsp,
                            };
                        }
                    } else if field == "len" {
                        expr = Expr::Len { obj: Box::new(expr), span: fsp };
                    } else {
                        expr = Expr::Field {
                            obj: Box::new(expr),
                            field,
                            span: fsp,
                        };
                    }
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Int(n) => {
                self.advance();
                Ok(Expr::Int(n, tok.span))
            }
            TokenKind::Float(s) => {
                self.advance();
                Ok(Expr::Float(s, tok.span))
            }
            TokenKind::True => {
                self.advance();
                Ok(Expr::Bool(true, tok.span))
            }
            TokenKind::False => {
                self.advance();
                Ok(Expr::Bool(false, tok.span))
            }
            TokenKind::Str(s) => {
                self.advance();
                Ok(Expr::Str(s, tok.span))
            }
            TokenKind::LParen => {
                self.advance();
                let e = self.parse_expr()?;
                self.expect(&TokenKind::RParen)?;
                Ok(e)
            }
            TokenKind::LBracket => {
                self.advance();
                let mut elems = Vec::new();
                while !matches!(self.peek().kind, TokenKind::RBracket | TokenKind::Eof) {
                    elems.push(self.parse_expr()?);
                    if matches!(self.peek().kind, TokenKind::Comma) {
                        self.advance();
                    }
                }
                self.expect(&TokenKind::RBracket)?;
                Ok(Expr::ArrayLit(elems, tok.span))
            }
            TokenKind::If => {
                self.advance();
                let cond = self.parse_expr()?;
                let then_blk = self.parse_block()?;
                self.skip_newlines();
                let else_blk = if matches!(self.peek().kind, TokenKind::Else) {
                    self.advance();
                    Some(self.parse_block()?)
                } else {
                    None
                };
                Ok(Expr::If {
                    cond: Box::new(cond),
                    then_blk,
                    else_blk,
                    span: tok.span,
                })
            }
            TokenKind::While => {
                self.advance();
                let cond = self.parse_expr()?;
                self.skip_newlines();
                let decreases = if matches!(self.peek().kind, TokenKind::Decreases) {
                    self.advance();
                    self.expect(&TokenKind::LBrace)?;
                    self.skip_newlines();
                    let d = self.parse_expr()?;
                    self.skip_newlines();
                    self.expect(&TokenKind::RBrace)?;
                    Some(Box::new(d))
                } else {
                    None
                };
                self.skip_newlines();
                let body = self.parse_block()?;
                Ok(Expr::While {
                    cond: Box::new(cond),
                    decreases,
                    body,
                    span: tok.span,
                })
            }
            TokenKind::For => {
                self.advance();
                let (var, _) = self.expect_ident()?;
                self.expect(&TokenKind::In)?;
                let start = self.parse_expr()?;
                self.expect(&TokenKind::DotDot)?;
                let end = self.parse_expr()?;
                self.skip_newlines();
                let body = self.parse_block()?;
                Ok(Expr::ForRange {
                    var,
                    start: Box::new(start),
                    end: Box::new(end),
                    body,
                    span: tok.span,
                })
            }
            TokenKind::Match => {
                self.advance();
                let scrutinee = self.parse_expr()?;
                self.expect(&TokenKind::LBrace)?;
                self.skip_newlines();
                let mut arms = Vec::new();
                while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                    let asp = self.peek().span;
                    let pattern = self.parse_pattern()?;
                    self.expect(&TokenKind::FatArrow)?;
                    let body = self.parse_expr()?;
                    arms.push(MatchArm { pattern, body, span: asp });
                    if matches!(self.peek().kind, TokenKind::Comma) {
                        self.advance();
                    }
                    self.skip_newlines();
                }
                self.expect(&TokenKind::RBrace)?;
                Ok(Expr::Match {
                    scrutinee: Box::new(scrutinee),
                    arms,
                    span: tok.span,
                })
            }
            TokenKind::Try => {
                self.advance();
                let body = self.parse_block()?;
                self.skip_newlines();
                let catch_body = if matches!(self.peek().kind, TokenKind::Catch) {
                    self.advance();
                    Some(self.parse_block()?)
                } else {
                    None
                };
                Ok(Expr::Try { body, catch_body, span: tok.span })
            }
            TokenKind::LBrace => {
                let b = self.parse_block()?;
                Ok(Expr::Block(b, tok.span))
            }
            TokenKind::Ident(name) => {
                self.advance();
                // Enum::Variant or Enum::Variant(payload)
                if matches!(self.peek().kind, TokenKind::ColonColon) {
                    self.advance();
                    let (vname, _) = self.expect_ident()?;
                    let payload = if matches!(self.peek().kind, TokenKind::LParen) {
                        self.advance();
                        let p = self.parse_expr()?;
                        self.expect(&TokenKind::RParen)?;
                        Some(Box::new(p))
                    } else {
                        None
                    };
                    return Ok(Expr::EnumVariant {
                        enum_name: Some(name),
                        variant: vname,
                        payload,
                        span: tok.span,
                    });
                }
                // Struct literal: `Point { x: 1.0, y: 2.0 }` (uppercase name + `{` with `}` or `ident :`)
                if name.chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(false)
                    && matches!(self.peek().kind, TokenKind::LBrace)
                {
                    let mut look = 1;
                    while matches!(self.peek_at(look).kind, TokenKind::Newline) {
                        look += 1;
                    }
                    let is_struct_lit = matches!(self.peek_at(look).kind, TokenKind::RBrace)
                        || (matches!(self.peek_at(look).kind, TokenKind::Ident(_))
                            && matches!(self.peek_at(look + 1).kind, TokenKind::Colon));
                    if is_struct_lit {
                        self.advance();
                        self.skip_newlines();
                        let mut fields = Vec::new();
                        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                            let (fname, _) = self.expect_ident()?;
                            self.expect(&TokenKind::Colon)?;
                            let fval = self.parse_expr()?;
                            fields.push((fname, fval));
                            if matches!(self.peek().kind, TokenKind::Comma) {
                                self.advance();
                            }
                            self.skip_newlines();
                        }
                        self.expect(&TokenKind::RBrace)?;
                        return Ok(Expr::StructLit {
                            name,
                            fields,
                            span: tok.span,
                        });
                    }
                }
                let mut full_name = name;
                while matches!(self.peek().kind, TokenKind::Dot)
                    && matches!(self.peek_at(1).kind, TokenKind::Ident(_))
                    && matches!(self.peek_at(2).kind, TokenKind::LParen | TokenKind::Dot)
                {
                    if !matches!(self.peek_at(2).kind, TokenKind::LParen) {
                        // check if service path like std.sys.Fs.write(...)
                        self.advance();
                        let (part, _) = self.expect_ident()?;
                        full_name.push('.');
                        full_name.push_str(&part);
                    } else {
                        break;
                    }
                }
                if matches!(self.peek().kind, TokenKind::Dot) {
                    if let TokenKind::Ident(m) = self.peek_at(1).kind.clone() {
                        if matches!(self.peek_at(2).kind, TokenKind::LParen)
                            && full_name.contains('.')
                        {
                            self.advance();
                            self.advance();
                            full_name.push('.');
                            full_name.push_str(&m);
                        }
                    }
                }
                if matches!(self.peek().kind, TokenKind::LParen) {
                    let args = self.parse_call_args()?;
                    Ok(Expr::Call { callee: full_name, args, span: tok.span })
                } else {
                    Ok(Expr::Var(full_name, tok.span))
                }
            }
            other => Err(ParseError {
                message: format!("expected expression, found {:?}", other),
                span: tok.span,
            }),
        }
    }

    fn parse_pattern(&mut self) -> Result<Pattern, ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Dot => {
                self.advance();
                let (name, _) = self.expect_ident()?;
                let binding = if matches!(self.peek().kind, TokenKind::LParen) {
                    self.advance();
                    let (b, _) = self.expect_ident()?;
                    self.expect(&TokenKind::RParen)?;
                    Some(b)
                } else {
                    None
                };
                Ok(Pattern::Variant { enum_name: None, name, binding })
            }
            TokenKind::Int(n) => {
                self.advance();
                Ok(Pattern::IntLit(n))
            }
            TokenKind::Minus => {
                self.advance();
                if let TokenKind::Int(n) = self.advance().kind {
                    Ok(Pattern::IntLit(-n))
                } else {
                    Err(ParseError { message: "expected integer after '-' in pattern".into(), span: tok.span })
                }
            }
            TokenKind::True => {
                self.advance();
                Ok(Pattern::BoolLit(true))
            }
            TokenKind::False => {
                self.advance();
                Ok(Pattern::BoolLit(false))
            }
            TokenKind::Ident(s) if s == "_" => {
                self.advance();
                Ok(Pattern::Wildcard)
            }
            TokenKind::Ident(s) => {
                self.advance();
                if matches!(self.peek().kind, TokenKind::ColonColon | TokenKind::Dot) {
                    self.advance();
                    let (vname, _) = self.expect_ident()?;
                    let binding = if matches!(self.peek().kind, TokenKind::LParen) {
                        self.advance();
                        let (b, _) = self.expect_ident()?;
                        self.expect(&TokenKind::RParen)?;
                        Some(b)
                    } else {
                        None
                    };
                    Ok(Pattern::Variant {
                        enum_name: Some(s),
                        name: vname,
                        binding,
                    })
                } else if matches!(self.peek().kind, TokenKind::LParen) {
                    self.advance();
                    let (b, _) = self.expect_ident()?;
                    self.expect(&TokenKind::RParen)?;
                    Ok(Pattern::Variant {
                        enum_name: None,
                        name: s,
                        binding: Some(b),
                    })
                } else {
                    Ok(Pattern::Ident(s))
                }
            }
            other => Err(ParseError {
                message: format!("expected pattern, found {:?}", other),
                span: tok.span,
            }),
        }
    }
}
