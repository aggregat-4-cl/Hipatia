pub mod ast;
pub mod arena;
pub mod lexer;
pub mod parser;
pub mod egraph;
pub mod poly_solver;
pub mod interval;
pub mod verifier;
pub mod x86_emitter;
pub mod elf64_obj;

pub use ast::{Expr, Fn, Program, Stmt, Ty, BinOp, UnOp};

pub fn lex(src: &str) -> Vec<lexer::Tok> { lexer::lex(src) }

pub fn parse(src: &str) -> Result<Program, String> { parser::parse(src) }

pub use verifier::verify;
pub use x86_emitter::compile_program;
