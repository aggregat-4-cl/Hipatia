// Lexer for .rt files.

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    Int(i64),
    Float(f64),
    Sym(String),
    Kw(String),
    Eof,
}

pub fn lex(src: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let b: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < b.len() && b[i + 1] == '/' {
            while i < b.len() && b[i] != '\n' { i += 1; }
            continue;
        }
        if c == '/' && i + 1 < b.len() && b[i + 1] == '*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') { i += 1; }
            i += 2;
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let mut s = String::new();
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') { s.push(b[i]); i += 1; }
            match s.as_str() {
                "fn" | "let" | "if" | "else" | "while" | "for" | "in" | "struct" | "extern"
                | "requires" | "ensures" | "invariant" | "ghost" | "pub" | "return"
                | "true" | "false" => out.push(Tok::Kw(s)),
                _ => out.push(Tok::Ident(s)),
            }
            continue;
        }
        if c.is_ascii_digit() {
            let mut s = String::new();
            while i < b.len() && b[i].is_ascii_digit() { s.push(b[i]); i += 1; }
            let mut is_float = false;
            if i + 1 < b.len() && b[i] == '.' && b[i + 1].is_ascii_digit() {
                is_float = true;
                s.push('.');
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() { s.push(b[i]); i += 1; }
            }
            if i < b.len() && (b[i] == 'e' || b[i] == 'E') {
                is_float = true;
                s.push('e');
                i += 1;
                if i < b.len() && (b[i] == '+' || b[i] == '-') { s.push(b[i]); i += 1; }
                while i < b.len() && b[i].is_ascii_digit() { s.push(b[i]); i += 1; }
            }
            if is_float {
                out.push(Tok::Float(s.parse::<f64>().unwrap()));
            } else {
                out.push(Tok::Int(s.parse::<i64>().unwrap()));
            }
            continue;
        }
        // two-char operators
        let two = if i + 1 < b.len() { format!("{}{}", b[i], b[i + 1]) } else { String::new() };
        match two.as_str() {
            "->" | "==" | "!=" | "<=" | ">=" | "&&" | "||" => { out.push(Tok::Sym(two)); i += 2; continue; }
            _ => {}
        }
        if "(){}[];,+-*/%<>!&:=.".contains(c) {
            out.push(Tok::Sym(c.to_string()));
            i += 1;
            continue;
        }
        i += 1;
    }
    out.push(Tok::Eof);
    out
}


pub fn bin_op_for(sym: &str) -> Option<crate::ast::BinOp> {
    match sym {
        "+" => Some(crate::ast::BinOp::Add),
        "-" => Some(crate::ast::BinOp::Sub),
        "*" => Some(crate::ast::BinOp::Mul),
        "/" => Some(crate::ast::BinOp::Div),
        "%" => Some(crate::ast::BinOp::Rem),
        "==" => Some(crate::ast::BinOp::Eq),
        "!=" => Some(crate::ast::BinOp::Ne),
        "<" => Some(crate::ast::BinOp::Lt),
        "<=" => Some(crate::ast::BinOp::LtE),
        ">" => Some(crate::ast::BinOp::Gt),
        ">=" => Some(crate::ast::BinOp::GtE),
        "&&" => Some(crate::ast::BinOp::And),
        "||" => Some(crate::ast::BinOp::Or),
        _ => None,
    }
}
