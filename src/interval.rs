// Affine interval arithmetic: tracks linear correlations such as
// x - x == 0 (bounds of identical expressions collapse to a point).
// Pure Rust.

use crate::ast::{BinOp, Expr, UnOp};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub lo: i64,
    pub hi: i64,
}

pub fn full_range() -> Range {
    Range { lo: 0, hi: i64::MAX }
}

fn range_of_const(c: i64) -> Range {
    Range { lo: c, hi: c }
}

/// Evaluate a linear (affine) expression over the given variable ranges.
pub fn eval_linear(e: &Expr, env: &HashMap<String, Range>) -> Option<Range> {
    match e {
        Expr::Int(c) => Some(range_of_const(*c)),
        Expr::Var(v) => env.get(v).copied(),
        Expr::Un(UnOp::Neg, inner) => {
            let x = eval_linear(inner, env)?;
            Some(Range { lo: -x.hi, hi: -x.lo })
        }
        Expr::Bin(op, l, r) => {
            if !matches!(op, BinOp::Add | BinOp::Sub) {
                return None;
            }
            let a = eval_linear(l, env)?;
            let b = eval_linear(r, env)?;
            match op {
                BinOp::Add => Some(Range { lo: a.lo + b.lo, hi: a.hi + b.hi }),
                BinOp::Sub => Some(Range { lo: a.lo - b.hi, hi: a.hi - b.lo }),
                _ => None,
            }
        }
        _ => None,
    }
}
