use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub line: usize,
    pub col: usize,
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.col)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    // Keywords
    Fn,
    Struct,
    Enum,
    Service,
    Layer,
    Let,
    Const,
    Mut,
    Move,
    View,
    If,
    Else,
    While,
    For,
    In,
    Import,
    Extern,
    Return,
    Fail,
    Try,
    Catch,
    Provide,
    Requires,
    Ensures,
    Decreases,
    Needs,
    Fails,
    Pure,
    Total,
    True,
    False,
    Match,
    // Identifiers & literals
    Ident(String),
    Int(i128),
    Float(String),
    Str(String),
    // Punctuation & operators
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Colon,
    ColonColon,
    Dot,
    DotDot,
    Arrow,
    FatArrow,
    Eq,
    EqEq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    Shl,
    Shr,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Amp,
    Pipe,
    Caret,
    AmpAmp,
    PipePipe,
    Bang,
    Question,
    Hash,
    At,
    Newline,
    Semicolon,
    Eof,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct LexError {
    pub message: String,
    pub span: Span,
}

pub fn tokenize(src: &str) -> Result<Vec<Token>, LexError> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut line = 1;
    let mut col = 1;
    let mut tokens = Vec::new();

    while i < chars.len() {
        let c = chars[i];
        let span = Span { line, col };

        // Whitespace (non-newline)
        if c == ' ' || c == '\t' || c == '\r' {
            i += 1;
            col += 1;
            continue;
        }
        if c == '\n' {
            tokens.push(Token { kind: TokenKind::Newline, span });
            i += 1;
            line += 1;
            col = 1;
            continue;
        }
        // Comments
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
                col += 1;
            }
            continue;
        }
        // String literal
        if c == '"' {
            i += 1;
            col += 1;
            let mut s = String::new();
            let mut closed = false;
            while i < chars.len() {
                let sc = chars[i];
                if sc == '"' {
                    i += 1;
                    col += 1;
                    closed = true;
                    break;
                } else if sc == '\\' && i + 1 < chars.len() {
                    let esc = chars[i + 1];
                    match esc {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'r' => s.push('\r'),
                        '"' => s.push('"'),
                        '\\' => s.push('\\'),
                        other => {
                            return Err(LexError {
                                message: format!("unknown escape sequence '\\{}'", other),
                                span: Span { line, col },
                            });
                        }
                    }
                    i += 2;
                    col += 2;
                } else {
                    if sc == '\n' {
                        line += 1;
                        col = 1;
                    } else {
                        col += 1;
                    }
                    s.push(sc);
                    i += 1;
                }
            }
            if !closed {
                return Err(LexError {
                    message: "unterminated string literal".into(),
                    span,
                });
            }
            tokens.push(Token { kind: TokenKind::Str(s), span });
            continue;
        }
        // Integer or Floating-point literal (careful: `0..10` must NOT lex as float!)
        if c.is_ascii_digit() {
            let mut s = String::new();
            let mut is_float = false;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '_') {
                if chars[i] != '_' {
                    s.push(chars[i]);
                }
                i += 1;
                col += 1;
            }
            if i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
                is_float = true;
                s.push('.');
                i += 1;
                col += 1;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '_') {
                    if chars[i] != '_' {
                        s.push(chars[i]);
                    }
                    i += 1;
                    col += 1;
                }
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                is_float = true;
                s.push(chars[i]);
                i += 1;
                col += 1;
                if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                    s.push(chars[i]);
                    i += 1;
                    col += 1;
                }
                while i < chars.len() && chars[i].is_ascii_digit() {
                    s.push(chars[i]);
                    i += 1;
                    col += 1;
                }
            }
            if is_float {
                tokens.push(Token { kind: TokenKind::Float(s), span });
            } else {
                let val = s.parse::<i128>().map_err(|_| LexError {
                    message: format!("invalid integer literal '{}'", s),
                    span,
                })?;
                tokens.push(Token { kind: TokenKind::Int(val), span });
            }
            continue;
        }
        // Identifier or keyword
        if c.is_ascii_alphabetic() || c == '_' {
            let mut s = String::new();
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                s.push(chars[i]);
                i += 1;
                col += 1;
            }
            let kind = match s.as_str() {
                "fn" => TokenKind::Fn,
                "struct" => TokenKind::Struct,
                "enum" => TokenKind::Enum,
                "service" => TokenKind::Service,
                "layer" => TokenKind::Layer,
                "let" => TokenKind::Let,
                "const" => TokenKind::Const,
                "mut" => TokenKind::Mut,
                "move" => TokenKind::Move,
                "view" => TokenKind::View,
                "if" => TokenKind::If,
                "else" => TokenKind::Else,
                "while" => TokenKind::While,
                "for" => TokenKind::For,
                "in" => TokenKind::In,
                "import" => TokenKind::Import,
                "extern" => TokenKind::Extern,
                "return" => TokenKind::Return,
                "fail" => TokenKind::Fail,
                "try" => TokenKind::Try,
                "catch" => TokenKind::Catch,
                "provide" => TokenKind::Provide,
                "requires" => TokenKind::Requires,
                "ensures" => TokenKind::Ensures,
                "decreases" => TokenKind::Decreases,
                "needs" => TokenKind::Needs,
                "fails" => TokenKind::Fails,
                "pure" => TokenKind::Pure,
                "total" => TokenKind::Total,
                "true" => TokenKind::True,
                "false" => TokenKind::False,
                "match" => TokenKind::Match,
                _ => TokenKind::Ident(s),
            };
            tokens.push(Token { kind, span });
            continue;
        }
        // Two-character operators
        let next = if i + 1 < chars.len() { Some(chars[i + 1]) } else { None };
        let two = match (c, next) {
            ('-', Some('>')) => Some(TokenKind::Arrow),
            ('=', Some('>')) => Some(TokenKind::FatArrow),
            ('=', Some('=')) => Some(TokenKind::EqEq),
            ('!', Some('=')) => Some(TokenKind::NotEq),
            ('<', Some('=')) => Some(TokenKind::LtEq),
            ('>', Some('=')) => Some(TokenKind::GtEq),
            ('<', Some('<')) => Some(TokenKind::Shl),
            ('>', Some('>')) => Some(TokenKind::Shr),
            ('&', Some('&')) => Some(TokenKind::AmpAmp),
            ('|', Some('|')) => Some(TokenKind::PipePipe),
            ('.', Some('.')) => Some(TokenKind::DotDot),
            (':', Some(':')) => Some(TokenKind::ColonColon),
            _ => None,
        };
        if let Some(tk) = two {
            tokens.push(Token { kind: tk, span });
            i += 2;
            col += 2;
            continue;
        }
        // Single-character punctuation
        let kind = match c {
            '(' => TokenKind::LParen,
            ')' => TokenKind::RParen,
            '{' => TokenKind::LBrace,
            '}' => TokenKind::RBrace,
            '[' => TokenKind::LBracket,
            ']' => TokenKind::RBracket,
            ',' => TokenKind::Comma,
            ':' => TokenKind::Colon,
            '.' => TokenKind::Dot,
            '=' => TokenKind::Eq,
            '<' => TokenKind::Lt,
            '>' => TokenKind::Gt,
            '+' => TokenKind::Plus,
            '-' => TokenKind::Minus,
            '*' => TokenKind::Star,
            '/' => TokenKind::Slash,
            '%' => TokenKind::Percent,
            '&' => TokenKind::Amp,
            '|' => TokenKind::Pipe,
            '^' => TokenKind::Caret,
            '!' => TokenKind::Bang,
            '?' => TokenKind::Question,
            '#' => TokenKind::Hash,
            '@' => TokenKind::At,
            ';' => TokenKind::Semicolon,
            other => {
                return Err(LexError {
                    message: format!("unexpected character '{}'", other),
                    span,
                });
            }
        };
        tokens.push(Token { kind, span });
        i += 1;
        col += 1;
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span { line, col },
    });
    Ok(tokens)
}
