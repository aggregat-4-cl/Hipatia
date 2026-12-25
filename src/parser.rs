// Recursive-descent parser for the .rt dialect accepted by hipatia.
// Supports: fn, struct, extern "C", let with optional type, assignment,
// if/else, while/for with explicit invariant blocks, pointers, slices,
// arrays, struct literals, field access, address-of and dereference.
// Pure Rust.

use crate::ast::{BinOp, Expr, ExternDecl, Fn, Program, Stmt, StructDef, Ty, UnOp};
use crate::lexer::{bin_op_for, Tok};

pub struct P {
    toks: Vec<Tok>,
    pos: usize,
}

impl P {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos.min(self.toks.len() - 1)]
    }
    fn advance(&mut self) -> Tok {
        let t = self.toks[self.pos].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }
    fn is_kw(&self, kw: &str) -> bool {
        matches!(self.peek(), Tok::Kw(k) if k == kw)
    }
    fn is_ident(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::Ident(k) if k == s)
    }
    fn eat_kw(&mut self, kw: &str) -> bool {
        if self.is_kw(kw) {
            self.advance();
            true
        } else {
            false
        }
    }
    fn eat_ident(&mut self, s: &str) -> bool {
        if self.is_ident(s) {
            self.advance();
            true
        } else {
            false
        }
    }
    fn eat_sym(&mut self, s: &str) -> bool {
        if matches!(self.peek(), Tok::Sym(x) if x == s) {
            self.advance();
            true
        } else {
            false
        }
    }
    fn expect_sym(&mut self, s: &str) -> Result<(), String> {
        if self.eat_sym(s) {
            Ok(())
        } else {
            Err(format!("expected '{}', got {:?}", s, self.peek()))
        }
    }
    fn expect_kw(&mut self, kw: &str) -> Result<(), String> {
        if self.eat_kw(kw) {
            Ok(())
        } else {
            Err(format!("expected '{}', got {:?}", kw, self.peek()))
        }
    }
    fn expect_ident(&mut self) -> Result<String, String> {
        match self.advance() {
            Tok::Ident(s) => Ok(s),
            Tok::Kw(s) => Ok(s),
            t => Err(format!("expected identifier, got {:?}", t)),
        }
    }

    fn parse_program(&mut self) -> Result<Program, String> {
        let mut prog = Program { structs: Vec::new(), fns: Vec::new(), externs: Vec::new() };
        while !matches!(self.peek(), Tok::Eof) {
            if self.eat_sym(";") {
                continue;
            }
            if self.is_kw("pub") {
                self.advance();
                continue;
            }
            if self.is_kw("fn") {
                let f = self.parse_fn()?;
                prog.fns.push(f);
            } else if self.is_kw("extern") {
                self.parse_extern(&mut prog)?;
            } else if self.is_kw("struct") {
                let sd = self.parse_struct()?;
                prog.structs.push(sd);
            } else {
                return Err(format!("unexpected token {:?}", self.peek()));
            }
        }
        Ok(prog)
    }

    fn parse_struct(&mut self) -> Result<StructDef, String> {
        self.expect_kw("struct")?;
        let name = self.expect_ident()?;
        self.expect_sym("{")?;
        let mut fields = Vec::new();
        loop {
            if self.eat_sym("}") {
                break;
            }
            if matches!(self.peek(), Tok::Eof) {
                return Err(format!("unterminated struct {}", name));
            }
            if self.eat_sym(",") || self.eat_sym(";") {
                continue;
            }
            let fname = self.expect_ident()?;
            self.expect_sym(":")?;
            let fty = self.parse_ty()?;
            fields.push((fname, fty));
            let _ = self.eat_sym(",") || self.eat_sym(";");
        }
        Ok(StructDef { name, fields })
    }

    fn parse_params(&mut self) -> Result<Vec<(String, Ty)>, String> {
        self.expect_sym("(")?;
        let mut params = Vec::new();
        if !self.eat_sym(")") {
            loop {
                let pn = self.expect_ident()?;
                self.expect_sym(":")?;
                let pt = self.parse_ty()?;
                params.push((pn, pt));
                if self.eat_sym(")") {
                    break;
                }
                self.expect_sym(",")?;
            }
        }
        Ok(params)
    }

    fn parse_fn(&mut self) -> Result<Fn, String> {
        self.expect_kw("fn")?;
        let name = self.expect_ident()?;
        let params = self.parse_params()?;
        let mut ret = None;
        if self.eat_sym("->") {
            ret = Some(self.parse_ty()?);
        }
        let mut requires = Vec::new();
        let mut ensures = Vec::new();
        loop {
            if self.eat_kw("requires") {
                let mut fs = self.parse_formula_block()?;
                requires.append(&mut fs);
            } else if self.eat_kw("ensures") {
                let mut fs = self.parse_formula_block()?;
                ensures.append(&mut fs);
            } else if self.is_kw("invariant") || self.is_kw("ghost") {
                self.advance();
                if matches!(self.peek(), Tok::Sym(s) if s == "{" || s == "(") {
                    if self.peek() == &Tok::Sym("(".to_string()) {
                        self.advance();
                        let _ = self.parse_expr()?;
                        let _ = self.eat_sym(")");
                    } else {
                        let _ = self.parse_formula_block()?;
                    }
                }
            } else {
                break;
            }
        }
        let body = self.parse_block()?;
        Ok(Fn { name, params, ret, requires, ensures, body })
    }

    fn parse_formula_block(&mut self) -> Result<Vec<Expr>, String> {
        self.expect_sym("{")?;
        let mut out = Vec::new();
        loop {
            if self.eat_sym("}") {
                break;
            }
            if matches!(self.peek(), Tok::Eof) {
                return Err("unterminated contract/invariant block".into());
            }
            if self.eat_sym(";") || self.eat_sym(",") {
                continue;
            }
            out.push(self.parse_expr()?);
            let _ = self.eat_sym(";") || self.eat_sym(",");
        }
        Ok(out)
    }

    fn parse_extern(&mut self, prog: &mut Program) -> Result<(), String> {
        self.expect_kw("extern")?;
        match self.advance() {
            Tok::Sym(c) if c == "C" => {}
            Tok::Ident(c) if c == "C" => {}
            t => return Err(format!("expected \"C\", got {:?}", t)),
        }
        self.expect_sym("{")?;
        loop {
            if self.eat_sym("}") {
                break;
            }
            if matches!(self.peek(), Tok::Eof) {
                break;
            }
            if self.eat_sym(";") {
                continue;
            }
            if !self.is_kw("fn") {
                return Err("expected fn in extern block".into());
            }
            self.expect_kw("fn")?;
            let name = self.expect_ident()?;
            let params = self.parse_params()?;
            let ret = if self.eat_sym("->") {
                Some(self.parse_ty()?)
            } else {
                None
            };
            let _ = self.eat_sym(";");
            prog.externs.push(ExternDecl { name, params, ret });
        }
        Ok(())
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, String> {
        self.expect_sym("{")?;
        let mut stmts = Vec::new();
        loop {
            if self.eat_sym("}") {
                break;
            }
            if matches!(self.peek(), Tok::Eof) {
                break;
            }
            if self.is_kw("else") {
                break;
            }
            if self.eat_sym(";") {
                continue;
            }
            stmts.push(self.parse_stmt()?);
        }
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, String> {
        if self.eat_kw("let") {
            let n = self.expect_ident()?;
            let mut ty = None;
            if self.eat_sym(":") {
                ty = Some(self.parse_ty()?);
            }
            self.expect_sym("=")?;
            let e = self.parse_expr()?;
            return Ok(Stmt::Let(n, ty, Box::new(e)));
        }
        if self.eat_kw("if") {
            let paren = self.eat_sym("(");
            let c = self.parse_expr()?;
            if paren {
                self.expect_sym(")")?;
            }
            let then = self.parse_block()?;
            let els = if self.eat_kw("else") {
                Some(self.parse_block()?)
            } else {
                None
            };
            return Ok(Stmt::If(c, then, els));
        }
        if self.eat_kw("while") {
            let paren = self.eat_sym("(");
            let c = self.parse_expr()?;
            if paren {
                self.expect_sym(")")?;
            }
            let mut invs = Vec::new();
            while self.eat_kw("invariant") {
                let mut f = self.parse_formula_block()?;
                invs.append(&mut f);
            }
            let body = self.parse_block()?;
            return Ok(Stmt::While(Box::new(c), invs, body));
        }
        if self.eat_kw("for") {
            let v = self.expect_ident()?;
            if !self.eat_kw("in") && !self.eat_ident("in") {
                return Err("expected 'in'".into());
            }
            let e = self.parse_expr()?;
            let mut invs = Vec::new();
            while self.eat_kw("invariant") {
                let mut f = self.parse_formula_block()?;
                invs.append(&mut f);
            }
            let body = self.parse_block()?;
            return Ok(Stmt::For(v, Box::new(e), invs, body));
        }
        if self.eat_kw("return") {
            if self.eat_sym(";") {
                return Ok(Stmt::Return(Box::new(Expr::Int(0))));
            }
            let e = self.parse_expr()?;
            return Ok(Stmt::Return(Box::new(e)));
        }
        let e = self.parse_expr()?;
        if self.eat_sym("=") {
            let rhs = self.parse_expr()?;
            return Ok(Stmt::Assign(Box::new(e), Box::new(rhs)));
        }
        Ok(Stmt::Expr(Box::new(e)))
    }

    fn parse_expr(&mut self) -> Result<Expr, String> {
        self.parse_or()
    }
    fn parse_or(&mut self) -> Result<Expr, String> {
        let mut l = self.parse_and()?;
        while matches!(self.peek(), Tok::Sym(s) if s == "||") {
            self.advance();
            let r = self.parse_and()?;
            l = Expr::Bin(BinOp::Or, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut l = self.parse_eq()?;
        while matches!(self.peek(), Tok::Sym(s) if s == "&&") {
            self.advance();
            let r = self.parse_eq()?;
            l = Expr::Bin(BinOp::And, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn parse_eq(&mut self) -> Result<Expr, String> {
        let mut l = self.parse_rel()?;
        loop {
            let op = match self.peek() {
                Tok::Sym(s) => bin_op_for(s),
                _ => None,
            };
            match op {
                Some(BinOp::Eq) | Some(BinOp::Ne) => {
                    self.advance();
                    let r = self.parse_rel()?;
                    l = Expr::Bin(op.unwrap(), Box::new(l), Box::new(r));
                }
                _ => break,
            }
        }
        Ok(l)
    }
    fn parse_rel(&mut self) -> Result<Expr, String> {
        let mut l = self.parse_add()?;
        loop {
            let op = match self.peek() {
                Tok::Sym(s) => bin_op_for(s),
                _ => None,
            };
            match op {
                Some(BinOp::Lt) | Some(BinOp::LtE) | Some(BinOp::Gt) | Some(BinOp::GtE) => {
                    self.advance();
                    let r = self.parse_add()?;
                    l = Expr::Bin(op.unwrap(), Box::new(l), Box::new(r));
                }
                _ => break,
            }
        }
        Ok(l)
    }
    fn parse_add(&mut self) -> Result<Expr, String> {
        let mut l = self.parse_mul()?;
        loop {
            let op = match self.peek() {
                Tok::Sym(s) if s == "+" || s == "-" => bin_op_for(s),
                _ => None,
            };
            if op.is_none() {
                break;
            }
            self.advance();
            let r = self.parse_mul()?;
            l = Expr::Bin(op.unwrap(), Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn parse_mul(&mut self) -> Result<Expr, String> {
        let mut l = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                Tok::Sym(s) if s == "*" || s == "/" || s == "%" => bin_op_for(s),
                _ => None,
            };
            if op.is_none() {
                break;
            }
            self.advance();
            let r = self.parse_unary()?;
            l = Expr::Bin(op.unwrap(), Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn parse_unary(&mut self) -> Result<Expr, String> {
        if self.eat_sym("-") {
            let e = self.parse_unary()?;
            return Ok(Expr::Un(UnOp::Neg, Box::new(e)));
        }
        if self.eat_sym("!") {
            let e = self.parse_unary()?;
            return Ok(Expr::Un(UnOp::Not, Box::new(e)));
        }
        if self.eat_sym("*") {
            let e = self.parse_unary()?;
            return Ok(Expr::Un(UnOp::Deref, Box::new(e)));
        }
        if self.eat_sym("&") {
            let _ = self.eat_ident("mut");
            let e = self.parse_unary()?;
            return Ok(Expr::Un(UnOp::AddrOf, Box::new(e)));
        }
        self.parse_postfix()
    }
    fn parse_postfix(&mut self) -> Result<Expr, String> {
        let mut e = self.parse_primary()?;
        loop {
            if self.eat_sym("[") {
                let idx = self.parse_expr()?;
                self.expect_sym("]")?;
                e = Expr::Index(Box::new(e), Box::new(idx));
            } else if self.eat_sym(".") {
                let f = self.expect_ident()?;
                e = Expr::Field(Box::new(e), f);
            } else if let Expr::Var(n) = &e {
                if self.eat_sym("(") {
                    let mut args = Vec::new();
                    if !self.eat_sym(")") {
                        loop {
                            args.push(self.parse_expr()?);
                            if self.eat_sym(")") {
                                break;
                            }
                            self.expect_sym(",")?;
                        }
                    }
                    e = Expr::Call(
                        n.clone(),
                        args.into_iter().map(|a| Box::new(a)).collect(),
                    );
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        Ok(e)
    }
    fn parse_primary(&mut self) -> Result<Expr, String> {
        match self.advance() {
            Tok::Int(i) => Ok(Expr::Int(i)),
            Tok::Float(f) => Ok(Expr::Float(f.to_bits())),
            Tok::Ident(s) => {
                // struct literal: Name { field: expr, ... }
                if matches!(self.peek(), Tok::Sym(x) if x == "{") {
                    self.advance();
                    let mut fields = Vec::new();
                    loop {
                        if self.eat_sym("}") {
                            break;
                        }
                        if matches!(self.peek(), Tok::Eof) {
                            return Err("unterminated struct literal".into());
                        }
                        let fname = self.expect_ident()?;
                        self.expect_sym(":")?;
                        let val = self.parse_expr()?;
                        fields.push((fname, Box::new(val)));
                        let _ = self.eat_sym(",") || self.eat_sym(";");
                    }
                    Ok(Expr::StructLit(s, fields))
                } else {
                    Ok(Expr::Var(s))
                }
            }
            Tok::Sym(ref s) if s == "(" => {
                let e = self.parse_expr()?;
                self.expect_sym(")")?;
                Ok(e)
            }
            Tok::Sym(ref s) if s == "[" => {
                let mut items: Vec<Box<Expr>> = Vec::new();
                if !self.eat_sym("]") {
                    loop {
                        items.push(Box::new(self.parse_expr()?));
                        if self.eat_sym("]") {
                            break;
                        }
                        self.expect_sym(",")?;
                    }
                }
                Ok(Expr::Array(items))
            }
            Tok::Kw(k) if k == "true" => Ok(Expr::Bool(true)),
            Tok::Kw(k) if k == "false" => Ok(Expr::Bool(false)),
            t => Err(format!("unexpected token {:?}", t)),
        }
    }
    fn parse_ty(&mut self) -> Result<Ty, String> {
        if self.eat_sym("*") {
            let mutable = if self.eat_ident("mut") {
                true
            } else {
                let _ = self.eat_ident("const");
                false
            };
            let inner = self.parse_ty()?;
            return Ok(Ty::Ptr(Box::new(inner), mutable));
        }
        if self.eat_sym("&") {
            let _ = self.eat_ident("mut");
            if self.eat_sym("[") {
                let inner = self.parse_ty()?;
                self.expect_sym("]")?;
                return Ok(Ty::Slice(Box::new(inner)));
            } else {
                let inner = self.parse_ty()?;
                return Ok(Ty::Ref(Box::new(inner)));
            }
        }
        if self.eat_sym("[") {
            let inner = self.parse_ty()?;
            self.expect_sym(";")?;
            let n = match self.advance() {
                Tok::Int(i) if i >= 0 => i as usize,
                t => return Err(format!("expected array length, got {:?}", t)),
            };
            self.expect_sym("]")?;
            return Ok(Ty::Array(Box::new(inner), n));
        }
        match self.advance() {
            Tok::Ident(s) | Tok::Kw(s) => match s.as_str() {
                "u8" => Ok(Ty::U8),
                "u16" => Ok(Ty::U16),
                "u32" => Ok(Ty::U32),
                "u64" => Ok(Ty::U64),
                "i8" => Ok(Ty::I8),
                "i16" => Ok(Ty::I16),
                "i32" => Ok(Ty::I32),
                "i64" => Ok(Ty::I64),
                "f32" => Ok(Ty::F32),
                "f64" => Ok(Ty::F64),
                "bool" => Ok(Ty::Bool),
                "usize" => Ok(Ty::Usize),
                other => Ok(Ty::Struct(other.to_string())),
            },
            t => Err(format!("expected type, got {:?}", t)),
        }
    }
}

pub fn parse(src: &str) -> Result<Program, String> {
    let toks = crate::lexer::lex(src);
    let mut p = P { toks, pos: 0 };
    p.parse_program()
}
