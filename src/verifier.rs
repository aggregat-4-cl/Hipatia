// Formal verification (fail-closed):
//  - array / pointer / slice bounds and capacity checks
//  - pointer validity (non-null) checks before dereference and FFI calls
//  - integer division-by-zero rejection (floating-point uses IEEE-754)
//  - explicit and inferred loop invariants (entry + preservation)
//  - requires => ensures deduction with E-Graph + Poly-Solver/Sturm
//  - linear arithmetic via Fourier-Motzkin over integer constraints
//  - structured, human-readable proof certificates
// Pure Rust. Credits: Aggregat 4 (Chile).

use crate::ast::*;
use crate::egraph;
use crate::interval::{self, Range};
use crate::poly_solver;
use std::collections::{BTreeMap, HashMap, HashSet};

pub struct FnProof {
    pub name: String,
    pub requires: Vec<String>,
    pub ensures: Vec<String>,
    pub steps: Vec<String>,
}

pub struct VerifyReport {
    pub fns: Vec<FnProof>,
    pub errors: Vec<String>,
}

pub type Layouts = HashMap<String, (Vec<(String, Ty, usize)>, usize, usize)>;

#[derive(Clone)]
struct Sig {
    params: Vec<(String, Ty)>,
    ret: Option<Ty>,
}

struct Ctx {
    env: HashMap<String, Expr>,
    types: HashMap<String, Ty>,
    assumptions: Vec<Expr>,
    steps: Vec<String>,
    errors: Vec<String>,
    structs: Layouts,
    sigs: HashMap<String, Sig>,
    externs: HashSet<String>,
}

fn align_up(x: usize, a: usize) -> usize {
    if a <= 1 {
        x
    } else {
        (x + a - 1) / a * a
    }
}

fn compute_layouts(prog: &Program) -> Layouts {
    let mut layouts: Layouts = HashMap::new();
    for _ in 0..3 {
        for sd in &prog.structs {
            let mut fields = Vec::new();
            let mut off = 0usize;
            let mut max_align = 1usize;
            for (fname, fty) in &sd.fields {
                let (sz, al) = fty.size_align(&layouts);
                off = align_up(off, al);
                fields.push((fname.clone(), fty.clone(), off));
                off += sz;
                max_align = max_align.max(al);
            }
            let size = align_up(off.max(1), max_align);
            layouts.insert(sd.name.clone(), (fields, size, max_align));
        }
    }
    layouts
}

// ---------- pretty printing ----------

pub fn expr_str(e: &Expr) -> String {
    match e {
        Expr::Int(c) => format!("{}", c),
        Expr::Float(bits) => {
            let f = f64::from_bits(*bits);
            format!("{}", f)
        }
        Expr::Bool(b) => format!("{}", b),
        Expr::Var(v) => v.clone(),
        Expr::Bin(op, l, r) => {
            let s = match op {
                BinOp::Add => "+", BinOp::Sub => "-", BinOp::Mul => "*",
                BinOp::Div => "/", BinOp::Rem => "%", BinOp::Eq => "==",
                BinOp::Ne => "!=", BinOp::Lt => "<", BinOp::LtE => "<=",
                BinOp::Gt => ">", BinOp::GtE => ">=", BinOp::And => "&&",
                BinOp::Or => "||",
            };
            format!("({} {} {})", expr_str(l), s, expr_str(r))
        }
        Expr::Un(op, x) => match op {
            UnOp::Not => format!("!{}", expr_str(x)),
            UnOp::Neg => format!("-{}", expr_str(x)),
            UnOp::Deref => format!("*{}", expr_str(x)),
            UnOp::AddrOf => format!("&{}", expr_str(x)),
        },
        Expr::Index(b, i) => format!("{}[{}]", expr_str(b), expr_str(i)),
        Expr::Array(items) => {
            let v: Vec<String> = items.iter().map(|x| expr_str(x)).collect();
            format!("[{}]", v.join(", "))
        }
        Expr::Call(n, args) => {
            let v: Vec<String> = args.iter().map(|x| expr_str(x)).collect();
            format!("{}({})", n, v.join(", "))
        }
        Expr::Field(b, f) => format!("{}.{}", expr_str(b), f),
        Expr::StructLit(n, fs) => {
            let v: Vec<String> = fs
                .iter()
                .map(|(k, x)| format!("{}: {}", k, expr_str(x)))
                .collect();
            format!("{} {{ {} }}", n, v.join(", "))
        }
    }
}

// ---------- type inference ----------

fn infer_ty(ctx: &Ctx, e: &Expr) -> Ty {
    match e {
        Expr::Int(_) => Ty::I64,
        Expr::Float(_) => Ty::F64,
        Expr::Bool(_) => Ty::Bool,
        Expr::Var(v) => ctx.types.get(v).cloned().unwrap_or(Ty::I64),
        Expr::Bin(op, l, r) => match op {
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::LtE | BinOp::Gt | BinOp::GtE
            | BinOp::And | BinOp::Or => Ty::Bool,
            _ => {
                let lt = infer_ty(ctx, l);
                let rt = infer_ty(ctx, r);
                if lt == Ty::F64 || rt == Ty::F64 {
                    Ty::F64
                } else if lt == Ty::F32 || rt == Ty::F32 {
                    Ty::F32
                } else {
                    Ty::I64
                }
            }
        },
        Expr::Un(op, x) => match op {
            UnOp::Not => Ty::Bool,
            UnOp::Neg => infer_ty(ctx, x),
            UnOp::Deref => match infer_ty(ctx, x) {
                Ty::Ptr(inner, _) | Ty::Ref(inner) => *inner,
                _ => Ty::I64,
            },
            UnOp::AddrOf => Ty::Ptr(Box::new(infer_ty(ctx, x)), false),
        },
        Expr::Index(b, _) => match infer_ty(ctx, b) {
            Ty::Array(el, _) | Ty::Slice(el) | Ty::Ptr(el, _) | Ty::Ref(el) => *el,
            _ => Ty::I64,
        },
        Expr::Array(items) => {
            let el = items.first().map(|x| infer_ty(ctx, x)).unwrap_or(Ty::I64);
            Ty::Array(Box::new(el), items.len())
        }
        Expr::Call(n, _) => {
            if n == "len" || n == "cap" {
                Ty::Usize
            } else {
                ctx.sigs
                    .get(n)
                    .and_then(|s| s.ret.clone())
                    .unwrap_or(Ty::I64)
            }
        }
        Expr::Field(b, f) => {
            let bt = infer_ty(ctx, b);
            let st = match bt {
                Ty::Struct(s) => Some(s),
                Ty::Ptr(inner, _) | Ty::Ref(inner) => match *inner {
                    Ty::Struct(s) => Some(s),
                    _ => None,
                },
                _ => None,
            };
            if let Some(s) = st {
                if let Some((fields, _, _)) = ctx.structs.get(&s) {
                    if let Some((_, ty, _)) = fields.iter().find(|(n, _, _)| n == f) {
                        return ty.clone();
                    }
                }
            }
            Ty::I64
        }
        Expr::StructLit(n, _) => Ty::Struct(n.clone()),
    }
}

fn is_float_ty(t: &Ty) -> bool {
    matches!(t, Ty::F32 | Ty::F64)
}

fn is_float_expr(ctx: &Ctx, e: &Expr) -> bool {
    is_float_ty(&infer_ty(ctx, e))
}

// ---------- substitution ----------

fn subst_expr(f: &Expr, pat: &Expr, rep: &Expr) -> Expr {
    fn go(e: &Expr, pat: &Expr, rep: &Expr) -> Expr {
        if e == pat {
            return rep.clone();
        }
        match e {
            Expr::Bin(op, l, r) => Expr::Bin(
                op.clone(),
                Box::new(go(l, pat, rep)),
                Box::new(go(r, pat, rep)),
            ),
            Expr::Un(op, i) => Expr::Un(op.clone(), Box::new(go(i, pat, rep))),
            Expr::Index(l, r) => Expr::Index(Box::new(go(l, pat, rep)), Box::new(go(r, pat, rep))),
            Expr::Call(n, args) => Expr::Call(
                n.clone(),
                args.iter().map(|a| Box::new(go(a, pat, rep))).collect(),
            ),
            Expr::Field(b, f) => Expr::Field(Box::new(go(b, pat, rep)), f.clone()),
            Expr::StructLit(n, fs) => Expr::StructLit(
                n.clone(),
                fs.iter()
                    .map(|(k, v)| (k.clone(), Box::new(go(v, pat, rep))))
                    .collect(),
            ),
            Expr::Array(items) => Expr::Array(
                items.iter().map(|a| Box::new(go(a, pat, rep))).collect(),
            ),
            other => other.clone(),
        }
    }
    go(f, pat, rep)
}

fn subst_env(e: &Expr, env: &HashMap<String, Expr>) -> Expr {
    match e {
        Expr::Var(v) => env.get(v).cloned().unwrap_or_else(|| Expr::Var(v.clone())),
        Expr::Bin(op, l, r) => Expr::Bin(
            op.clone(),
            Box::new(subst_env(l, env)),
            Box::new(subst_env(r, env)),
        ),
        Expr::Un(op, i) => Expr::Un(op.clone(), Box::new(subst_env(i, env))),
        Expr::Index(l, r) => Expr::Index(Box::new(subst_env(l, env)), Box::new(subst_env(r, env))),
        Expr::Call(n, args) => Expr::Call(
            n.clone(),
            args.iter().map(|a| Box::new(subst_env(a, env))).collect(),
        ),
        Expr::Field(b, f) => Expr::Field(Box::new(subst_env(b, env)), f.clone()),
        Expr::StructLit(n, fs) => Expr::StructLit(
            n.clone(),
            fs.iter()
                .map(|(k, v)| (k.clone(), Box::new(subst_env(v, env))))
                .collect(),
        ),
        Expr::Array(items) => Expr::Array(
            items.iter().map(|a| Box::new(subst_env(a, env))).collect(),
        ),
        other => other.clone(),
    }
}

// ---------- linear forms & Fourier-Motzkin ----------

#[derive(Clone, Debug)]
struct Lin {
    c: f64,
    v: BTreeMap<String, f64>,
}

impl Lin {
    fn constant(c: f64) -> Lin {
        Lin { c, v: BTreeMap::new() }
    }
    fn var(name: String) -> Lin {
        let mut v = BTreeMap::new();
        v.insert(name, 1.0);
        Lin { c: 0.0, v }
    }
    fn add(&self, o: &Lin) -> Lin {
        let mut r = self.clone();
        r.c += o.c;
        for (k, a) in &o.v {
            *r.v.entry(k.clone()).or_insert(0.0) += a;
        }
        r.v.retain(|_, a| a.abs() > 1e-12);
        r
    }
    fn sub(&self, o: &Lin) -> Lin {
        self.add(&o.scale(-1.0))
    }
    fn scale(&self, k: f64) -> Lin {
        let mut r = self.clone();
        r.c *= k;
        for a in r.v.values_mut() {
            *a *= k;
        }
        r
    }
    fn is_const(&self) -> bool {
        self.v.is_empty()
    }
}

fn lin_of(e: &Expr, ctx: &Ctx) -> Option<Lin> {
    match e {
        Expr::Int(c) => Some(Lin::constant(*c as f64)),
        Expr::Var(v) => Some(Lin::var(v.clone())),
        Expr::Un(UnOp::Neg, x) => Some(lin_of(x, ctx)?.scale(-1.0)),
        Expr::Bin(op, l, r) => match op {
            BinOp::Add => Some(lin_of(l, ctx)?.add(&lin_of(r, ctx)?)),
            BinOp::Sub => Some(lin_of(l, ctx)?.sub(&lin_of(r, ctx)?)),
            BinOp::Mul => {
                let a = lin_of(l, ctx)?;
                let b = lin_of(r, ctx)?;
                if a.is_const() {
                    Some(b.scale(a.c))
                } else if b.is_const() {
                    Some(a.scale(b.c))
                } else {
                    None
                }
            }
            _ => None,
        },
        Expr::Call(name, args) if name == "len" && args.len() == 1 => {
            if let Expr::Var(v) = args[0].as_ref() {
                if let Some(Ty::Array(_, n)) = ctx.types.get(v) {
                    return Some(Lin::constant(*n as f64));
                }
            }
            Some(Lin::var(format!("len({})", expr_str(&args[0]))))
        }
        Expr::Call(name, args) if name == "cap" && args.len() == 1 => {
            Some(Lin::var(format!("cap({})", expr_str(&args[0]))))
        }
        _ => None,
    }
}

/// Convert a comparison formula into linear constraints `lin <= 0`
/// (integer strict inequalities become `lin + 1 <= 0`).
fn formula_cons(f: &Expr, ctx: &Ctx) -> Vec<Lin> {
    match f {
        Expr::Bool(true) => vec![],
        Expr::Bool(false) => vec![Lin::constant(1.0)],
        Expr::Bin(BinOp::And, l, r) => {
            let mut a = formula_cons(l, ctx);
            a.extend(formula_cons(r, ctx));
            a
        }
        Expr::Bin(op, l, r) => {
            let (a, b) = match (lin_of(l, ctx), lin_of(r, ctx)) {
                (Some(a), Some(b)) => (a, b),
                _ => return vec![],
            };
            let diff = a.sub(&b);
            match op {
                BinOp::Lt => vec![diff.add(&Lin::constant(1.0))],
                BinOp::LtE => vec![diff],
                BinOp::Gt => vec![diff.scale(-1.0).add(&Lin::constant(1.0))],
                BinOp::GtE => vec![diff.scale(-1.0)],
                BinOp::Eq => vec![diff.clone(), diff.scale(-1.0)],
                _ => vec![],
            }
        }
        _ => vec![],
    }
}

fn fm_infeasible(cons: &[Lin]) -> bool {
    let mut cs: Vec<Lin> = cons
        .iter()
        .filter(|c| !(c.is_const() && c.c <= 1e-9))
        .cloned()
        .collect();
    // If a constant constraint is already violated, infeasible.
    if cs.iter().any(|c| c.is_const() && c.c > 1e-9) {
        return true;
    }
    cs.retain(|c| !c.is_const());
    let mut vars: Vec<String> = Vec::new();
    for c in &cs {
        for k in c.v.keys() {
            if !vars.contains(k) {
                vars.push(k.clone());
            }
        }
    }
    for v in vars {
        let mut pos: Vec<Lin> = Vec::new();
        let mut neg: Vec<Lin> = Vec::new();
        let mut zero: Vec<Lin> = Vec::new();
        for c in cs {
            let a = *c.v.get(&v).unwrap_or(&0.0);
            let mut rest = c.clone();
            rest.v.remove(&v);
            if a > 1e-12 {
                pos.push(rest.scale(1.0 / a));
            } else if a < -1e-12 {
                neg.push(rest.scale(1.0 / (-a)));
            } else {
                zero.push(rest);
            }
        }
        let mut next = zero;
        for p in &pos {
            for n in &neg {
                next.push(p.add(n));
            }
        }
        if next.len() > 4000 {
            return false; // give up safely (fail-closed: cannot prove)
        }
        if next.iter().any(|c| c.is_const() && c.c > 1e-9) {
            return true;
        }
        cs = next;
        cs.retain(|c| !c.is_const());
    }
    cs.iter().any(|c| c.is_const() && c.c > 1e-9)
}

fn prove_linear(ctx: &Ctx, goal: &Expr) -> Option<String> {
    // goal must be a comparison
    let (op, l, r) = match goal {
        Expr::Bin(op, l, r) => (op, l, r),
        _ => return None,
    };
    let a = lin_of(l, ctx)?;
    let b = lin_of(r, ctx)?;
    let mut base: Vec<Lin> = Vec::new();
    for asm in &ctx.assumptions {
        base.extend(formula_cons(asm, ctx));
    }
    match op {
        BinOp::Lt | BinOp::LtE | BinOp::Gt | BinOp::GtE => {
            // negation of goal
            let neg_cons = match op {
                BinOp::Lt => vec![b.sub(&a)],            // neg(l<r): l >= r  => r-l <= 0
                BinOp::LtE => vec![b.sub(&a).add(&Lin::constant(1.0))], // neg(l<=r): l > r => r-l+1 <= 0
                BinOp::Gt => vec![a.sub(&b)],            // neg(l>r): l <= r  => l-r <= 0
                BinOp::GtE => vec![a.sub(&b).add(&Lin::constant(1.0))], // neg(l>=r): l < r => l-r+1 <= 0
                _ => unreachable!(),
            };
            let mut all = base.clone();
            all.extend(neg_cons);
            if fm_infeasible(&all) {
                Some(format!(
                    "Fourier-Motzkin over {} assumed fact(s) proved {}",
                    ctx.assumptions.len(),
                    expr_str(goal)
                ))
            } else {
                None
            }
        }
        BinOp::Eq => {
            // prove a <= b and b <= a
            let mut all1 = base.clone();
            all1.push(b.sub(&a).add(&Lin::constant(1.0))); // neg(a<=b): a > b
            let mut all2 = base.clone();
            all2.push(a.sub(&b).add(&Lin::constant(1.0))); // neg(b<=a): b > a
            if fm_infeasible(&all1) && fm_infeasible(&all2) {
                Some(format!(
                    "Fourier-Motzkin proved equality {} from {} assumed fact(s)",
                    expr_str(goal),
                    ctx.assumptions.len()
                ))
            } else {
                None
            }
        }
        _ => None,
    }
}

// ---------- interval derivation (affine ranges) ----------

fn derive_intervals(ctx: &Ctx) -> HashMap<String, Range> {
    let big = 1_000_000_000i64;
    let mut ranges: HashMap<String, Range> = HashMap::new();
    let mut names: Vec<String> = ctx.assumptions.iter().flat_map(|a| egraph::expr_vars(a)).collect();
    names.sort();
    names.dedup();
    for n in &names {
        ranges.insert(n.clone(), Range { lo: -big, hi: big });
    }
    for _ in 0..4 {
        let mut changed = false;
        for asm in &ctx.assumptions {
            for con in formula_cons(asm, ctx) {
                for (v, coeff) in con.v.clone() {
                    if coeff.abs() < 1e-12 {
                        continue;
                    }
                    // rest = con - coeff*v
                    let mut rest_min = con.c;
                    let mut rest_max = con.c;
                    let mut ok = true;
                    for (u, a) in &con.v {
                        if *u == v {
                            continue;
                        }
                        let rg = ranges.get(u).copied().unwrap_or(Range { lo: -big, hi: big });
                        let (t1, t2) = (a * rg.lo as f64, a * rg.hi as f64);
                        rest_min += t1.min(t2);
                        rest_max += t1.max(t2);
                        if !rest_min.is_finite() || !rest_max.is_finite() {
                            ok = false;
                            break;
                        }
                    }
                    if !ok {
                        continue;
                    }
                    let r = ranges.get(&v).copied().unwrap_or(Range { lo: -big, hi: big });
                    if coeff > 0.0 {
                        // v <= -rest_min / coeff
                        let ub = ((-rest_min) / coeff).floor() as i64;
                        let ub = ub.clamp(-big, big);
                        if ub < r.hi {
                            ranges.insert(v.clone(), Range { lo: r.lo, hi: ub });
                            changed = true;
                        }
                    } else {
                        // v >= rest_min / (-coeff)
                        let lb = (rest_min / (-coeff)).ceil() as i64;
                        let lb = lb.clamp(-big, big);
                        if lb > r.lo {
                            ranges.insert(v.clone(), Range { lo: lb, hi: r.hi });
                            changed = true;
                        }
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    ranges
}

fn interval_summary(ctx: &Ctx, e: &Expr) -> Option<String> {
    let vars = egraph::expr_vars(e);
    if vars.is_empty() {
        return None;
    }
    let ranges = derive_intervals(ctx);
    let mut parts = Vec::new();
    for v in vars {
        if let Some(r) = ranges.get(&v) {
            if r.lo != -1_000_000_000 || r.hi != 1_000_000_000 {
                parts.push(format!("{} in [{}, {}]", v, r.lo, r.hi));
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(format!("Affine-Interval ranges: {}", parts.join(", ")))
    }
}

// ---------- proving formulas ----------

fn is_zero(e: &Expr) -> bool {
    matches!(e, Expr::Int(0))
}

fn prove_ne(ctx: &Ctx, l: &Expr, r: &Expr) -> Result<String, String> {
    // non-null address of a local/field/index object
    if is_zero(r) {
        if matches!(l, Expr::Un(UnOp::AddrOf, _)) {
            return Ok(format!("address-of is non-null: {} != 0", expr_str(l)));
        }
    }
    if is_zero(l) {
        if matches!(r, Expr::Un(UnOp::AddrOf, _)) {
            return Ok(format!("address-of is non-null: {} != 0", expr_str(r)));
        }
    }
    if egraph::proves_equal(l, r) {
        return Err(format!("cannot prove inequality: {} == {}", expr_str(l), expr_str(r)));
    }
    let ls = expr_str(l);
    let rs = expr_str(r);
    // direct assumption match
    for a in &ctx.assumptions {
        match a {
            Expr::Bin(BinOp::Ne, al, ar) => {
                let direct = (expr_str(al) == ls && expr_str(ar) == rs)
                    || (expr_str(al) == rs && expr_str(ar) == ls);
                let equiv = (egraph::proves_equal(al, l) && egraph::proves_equal(ar, r))
                    || (egraph::proves_equal(al, r) && egraph::proves_equal(ar, l));
                if direct || equiv {
                    return Ok(format!(
                        "assumption {} proves {} != {}",
                        expr_str(a),
                        ls,
                        rs
                    ));
                }
            }
            _ => {}
        }
    }
    // prove a strict ordering via Fourier-Motzkin
    for op in [BinOp::Gt, BinOp::Lt] {
        let goal = Expr::Bin(op, Box::new(l.clone()), Box::new(r.clone()));
        if let Some(d) = prove_linear(ctx, &goal) {
            return Ok(format!("{} (implies {} != {})", d, ls, rs));
        }
    }
    // affine intervals disjoint
    let ranges = derive_intervals(ctx);
    let lin_l = lin_of(l, ctx);
    let lin_r = lin_of(r, ctx);
    if let (Some(ll), Some(rr)) = (lin_l, lin_r) {
        let mut il = Range { lo: 0, hi: 0 };
        let mut ok = true;
        for (v, a) in &ll.v {
            let rg = ranges.get(v).copied().unwrap_or(Range { lo: -1_000_000_000, hi: 1_000_000_000 });
            let t1 = a * rg.lo as f64;
            let t2 = a * rg.hi as f64;
            let (lo, hi) = (t1.min(t2).ceil() as i64, t1.max(t2).floor() as i64);
            if !ok {
                break;
            }
            il.lo += lo;
            il.hi += hi;
        }
        let _ = &mut ok;
        let mut ir = Range { lo: 0, hi: 0 };
        for (v, a) in &rr.v {
            let rg = ranges.get(v).copied().unwrap_or(Range { lo: -1_000_000_000, hi: 1_000_000_000 });
            let t1 = a * rg.lo as f64;
            let t2 = a * rg.hi as f64;
            let (lo, hi) = (t1.min(t2).ceil() as i64, t1.max(t2).floor() as i64);
            ir.lo += lo;
            ir.hi += hi;
        }
        let ilc = Range { lo: il.lo + ll.c.ceil() as i64, hi: il.hi + ll.c.floor() as i64 };
        let irc = Range { lo: ir.lo + rr.c.ceil() as i64, hi: ir.hi + rr.c.floor() as i64 };
        if ilc.hi < irc.lo || irc.hi < ilc.lo {
            return Ok(format!(
                "Affine-Interval proved {} != {} (disjoint ranges [{}, {}] and [{}, {}])",
                ls, rs, ilc.lo, ilc.hi, irc.lo, irc.hi
            ));
        }
    }
    Err(format!("cannot prove inequality: {} != {}", ls, rs))
}

fn negate_cmp(op: &BinOp) -> Option<BinOp> {
    match op {
        BinOp::Lt => Some(BinOp::GtE),
        BinOp::LtE => Some(BinOp::Gt),
        BinOp::Gt => Some(BinOp::LtE),
        BinOp::GtE => Some(BinOp::Lt),
        _ => None,
    }
}

/// Prove a formula under the current assumptions. Returns structured steps.
fn prove_formula(ctx: &Ctx, f: &Expr) -> Result<Vec<String>, String> {
    let goal = subst_env(f, &ctx.env);
    match &goal {
        Expr::Bool(true) => return Ok(vec!["trivial boolean true".to_string()]),
        Expr::Bool(false) => return Err("formula is false".to_string()),
        Expr::Bin(BinOp::And, l, r) => {
            let mut s = prove_formula(ctx, l)?;
            s.extend(prove_formula(ctx, r)?);
            return Ok(s);
        }
        Expr::Bin(BinOp::Or, l, r) => {
            if let Ok(s) = prove_formula(ctx, l) {
                return Ok(s);
            }
            return prove_formula(ctx, r);
        }
        Expr::Un(UnOp::Not, inner) => {
            match inner.as_ref() {
                Expr::Bin(op, l, r) if negate_cmp(op).is_some() => {
                    let ng = Expr::Bin(negate_cmp(op).unwrap(), l.clone(), r.clone());
                    return prove_formula(ctx, &ng).map(|mut v| {
                        v.push(format!("negation: {} proved", expr_str(&goal)));
                        v
                    });
                }
                _ => return Err(format!("cannot prove negation {}", expr_str(&goal))),
            }
        }
        Expr::Bin(op, l, r) => {
            let mut steps: Vec<String> = Vec::new();
            match op {
                BinOp::Eq => {
                    // 1) E-Graph + polynomial canonical form
                    let (ok, rules) = egraph::proves_equal_traced(l, r);
                    if ok {
                        let rule_s = if rules.is_empty() {
                            "no rewrite needed (structurally identical)".to_string()
                        } else {
                            rules.join(", ")
                        };
                        steps.push(format!(
                            "[E-Graph] rules: {}; proved equivalence of {} and {}",
                            rule_s,
                            expr_str(l),
                            expr_str(r)
                        ));
                    } else if let Some(d) = prove_linear(ctx, &goal) {
                        steps.push(format!("[Linear] {}", d));
                    } else if let Some(diag) = interval_summary(ctx, &goal) {
                        steps.push(format!("[Affine-Interval] {}", diag));
                        return Err(format!(
                            "algebraic equivalence failed: {} != {}",
                            expr_str(l),
                            expr_str(r)
                        ));
                    } else {
                        return Err(format!(
                            "algebraic equivalence failed: {} != {}",
                            expr_str(l),
                            expr_str(r)
                        ));
                    }
                }
                BinOp::Ne => {
                    let d = prove_ne(ctx, l, r)?;
                    steps.push(format!("[Pointer/Logic] {}", d));
                }
                BinOp::Lt | BinOp::LtE | BinOp::Gt | BinOp::GtE => {
                    let mut proved = false;
                    if let Some(d) = prove_linear(ctx, &goal) {
                        steps.push(format!("[Linear/Fourier-Motzkin] {}", d));
                        proved = true;
                    }
                    if let Some(diag) = interval_summary(ctx, &goal) {
                        steps.push(format!("[Affine-Interval] {}", diag));
                    }
                    if !proved {
                        // Global polynomial / Sturm decision
                        if let Some((c, diag)) = poly_solver::compare_polys_detail(l, r) {
                            let ok = match op {
                                BinOp::Lt => c == -1,
                                BinOp::LtE => c <= 0,
                                BinOp::Gt => c == 1,
                                BinOp::GtE => c >= 0,
                                _ => false,
                            };
                            if ok {
                                steps.push(format!(
                                    "[Poly-Solver/Sturm] {}; proved {}",
                                    diag,
                                    expr_str(&goal)
                                ));
                                proved = true;
                            }
                        }
                    }
                    if !proved {
                        return Err(format!("formula not provable: {}", expr_str(&goal)));
                    }
                }
                _ => {
                    return Err(format!("unsupported boolean operator in formula: {}", expr_str(&goal)));
                }
            }
            Ok(steps)
        }
        Expr::Var(_) => Err(format!("formula is not a provable comparison: {}", expr_str(&goal))),
        _ => Err(format!("unsupported formula: {}", expr_str(&goal))),
    }
}

fn check_formula(ctx: &mut Ctx, f: &Expr) -> Result<(), String> {
    match prove_formula(ctx, f) {
        Ok(steps) => {
            for s in steps {
                ctx.steps.push(s);
            }
            Ok(())
        }
        Err(e) => Err(e),
    }
}

// ---------- safety checks ----------

fn check_pointer_nonnull(ctx: &mut Ctx, p: &Expr, context: &str) -> Result<(), String> {
    let goal = Expr::Bin(BinOp::Ne, Box::new(p.clone()), Box::new(Expr::Int(0)));
    match prove_formula(ctx, &goal) {
        Ok(steps) => {
            for s in steps {
                ctx.steps.push(format!("[Pointer/{}] {}", context, s));
            }
            Ok(())
        }
        Err(_) => Err(format!(
            "pointer validity failed ({}): {} is not provably non-null; add requires {{ {} != 0 }}",
            context,
            expr_str(p),
            expr_str(p)
        )),
    }
}

fn check_bound(ctx: &mut Ctx, goal: &Expr, kind: &str) -> Result<(), String> {
    match prove_formula(ctx, goal) {
        Ok(steps) => {
            for s in steps {
                ctx.steps.push(format!("[{}] {}", kind, s));
            }
            Ok(())
        }
        Err(_) => Err(format!("{} failed: cannot prove {}", kind, expr_str(goal))),
    }
}

fn base_type(ctx: &Ctx, e: &Expr) -> Ty {
    infer_ty(ctx, e)
}

fn check_expr_safety(ctx: &mut Ctx, e: &Expr) {
    match e {
        Expr::Bin(op, l, r) => {
            if matches!(op, BinOp::Div | BinOp::Rem) {
                let is_float = is_float_expr(ctx, l) || is_float_expr(ctx, r);
                if !is_float {
                    let r_sub = subst_env(r, &ctx.env);
                    let goal = Expr::Bin(BinOp::Ne, Box::new(r_sub.clone()), Box::new(Expr::Int(0)));
                    match prove_formula(ctx, &goal) {
                        Ok(steps) => {
                            for s in steps {
                                ctx.steps.push(format!("[Div-by-zero safety] {}", s));
                            }
                        }
                        Err(_) => {
                            err(
                                ctx,
                                format!(
                                    "possible division by zero: divisor {} is not provably nonzero",
                                    expr_str(&r_sub)
                                ),
                            );
                            return;
                        }
                    }
                }
            }
            check_expr_safety(ctx, l);
            check_expr_safety(ctx, r);
        }
        Expr::Un(UnOp::Deref, inner) => {
            check_expr_safety(ctx, inner);
            if let Err(m) = check_pointer_nonnull(ctx, inner, "deref") {
                err(ctx, m);
                return;
            }
        }
        Expr::Un(UnOp::AddrOf, inner) => {
            // Taking the address of an indexed expression must respect bounds.
            check_expr_safety(ctx, inner);
        }
        Expr::Un(_, inner) => check_expr_safety(ctx, inner),
        Expr::Index(base, idx) => {
            let idx_sub = subst_env(idx, &ctx.env);
            let bty = base_type(ctx, base);
            let mut ok = true;
            match &bty {
                Ty::Array(_, n) => {
                    let n = *n;
                    if let Err(m) = check_bound(
                        ctx,
                        &Expr::Bin(BinOp::GtE, Box::new(idx_sub.clone()), Box::new(Expr::Int(0))),
                        "Bounds",
                    ) {
                        err(ctx, m);
                        ok = false;
                    }
                    if ok {
                        if let Err(m) = check_bound(
                            ctx,
                            &Expr::Bin(
                                BinOp::Lt,
                                Box::new(idx_sub.clone()),
                                Box::new(Expr::Int(n as i64)),
                            ),
                            "Bounds",
                        ) {
                            err(ctx, m);
                            ok = false;
                        }
                    }
                    if ok {
                        ctx.steps.push(format!(
                            "[Bounds] array index {} proven in [0, {}) (len={})",
                            expr_str(&idx_sub),
                            n,
                            n
                        ));
                    }
                }
                Ty::Slice(_) => {
                    if let Err(m) = check_pointer_nonnull(ctx, base, "slice") {
                        err(ctx, m);
                        ok = false;
                    }
                    if ok {
                        let len_expr = Expr::Call("len".to_string(), vec![Box::new(base.as_ref().clone())]);
                        if let Err(m) = check_bound(
                            ctx,
                            &Expr::Bin(BinOp::GtE, Box::new(idx_sub.clone()), Box::new(Expr::Int(0))),
                            "Bounds",
                        ) {
                            err(ctx, m);
                            ok = false;
                        }
                        if ok {
                            if let Err(m) = check_bound(
                                ctx,
                                &Expr::Bin(BinOp::Lt, Box::new(idx_sub.clone()), Box::new(len_expr)),
                                "Bounds",
                            ) {
                                err(ctx, m);
                                ok = false;
                            }
                        }
                    }
                }
                Ty::Ptr(_, _) | Ty::Ref(_) => {
                    if let Err(m) = check_pointer_nonnull(ctx, base, "index") {
                        err(ctx, m);
                        ok = false;
                    }
                    if ok {
                        if let Err(m) = check_bound(
                            ctx,
                            &Expr::Bin(BinOp::GtE, Box::new(idx_sub.clone()), Box::new(Expr::Int(0))),
                            "Bounds",
                        ) {
                            err(ctx, m);
                            ok = false;
                        }
                    }
                    if ok {
                        let cap_expr = Expr::Call("cap".to_string(), vec![Box::new(base.as_ref().clone())]);
                        if let Err(m) = check_bound(
                            ctx,
                            &Expr::Bin(BinOp::Lt, Box::new(idx_sub.clone()), Box::new(cap_expr)),
                            "Capacity",
                        ) {
                            err(ctx, m);
                            ok = false;
                        }
                    }
                }
                _ => {
                    // Fall back to known array literals in the symbolic env
                    let len = match base.as_ref() {
                        Expr::Array(items) => Some(items.len()),
                        Expr::Var(v) => match ctx.env.get(v) {
                            Some(Expr::Array(items)) => Some(items.len()),
                            _ => None,
                        },
                        _ => None,
                    };
                    if let Some(n) = len {
                        let rng = interval::eval_linear(&idx_sub, &derive_intervals(ctx));
                        let ok_i = match rng {
                            Some(r) => r.lo >= 0 && r.hi < n as i64,
                            None => false,
                        };
                        if !ok_i {
                            if let Err(m) = check_bound(
                                ctx,
                                &Expr::Bin(BinOp::GtE, Box::new(idx_sub.clone()), Box::new(Expr::Int(0))),
                                "Bounds",
                            ) {
                                err(ctx, m);
                                ok = false;
                            }
                            if ok {
                                if let Err(m) = check_bound(
                                    ctx,
                                    &Expr::Bin(
                                        BinOp::Lt,
                                        Box::new(idx_sub.clone()),
                                        Box::new(Expr::Int(n as i64)),
                                    ),
                                    "Bounds",
                                ) {
                                    err(ctx, m);
                                    ok = false;
                                }
                            }
                        } else {
                            ctx.steps.push(format!(
                                "[Bounds/Affine-Interval] index {} in [0, {})",
                                expr_str(&idx_sub),
                                n
                            ));
                        }
                    } else {
                        err(
                            ctx,
                            format!(
                                "out-of-bounds access: arr[{}] (unknown length)",
                                expr_str(&idx_sub)
                            ),
                        );
                        ok = false;
                    }
                }
            }
            check_expr_safety(ctx, base);
            check_expr_safety(ctx, idx);
            let _ = ok;
        }
        Expr::Field(base, fname) => {
            let bty = base_type(ctx, base);
            let (st, through_ptr) = match &bty {
                Ty::Struct(s) => (Some(s.clone()), false),
                Ty::Ptr(inner, _) | Ty::Ref(inner) => match inner.as_ref() {
                    Ty::Struct(s) => (Some(s.clone()), true),
                    _ => (None, true),
                },
                _ => (None, false),
            };
            if through_ptr {
                if let Err(m) = check_pointer_nonnull(ctx, base, "field") {
                    err(ctx, m);
                }
            }
            if let Some(s) = st {
                match ctx.structs.get(&s) {
                    Some((fields, _, _)) => {
                        if !fields.iter().any(|(n, _, _)| n == fname) {
                            err(ctx, format!("unknown field '{}' on struct '{}'", fname, s));
                        }
                    }
                    None => err(ctx, format!("unknown struct '{}'", s)),
                }
            } else {
                err(ctx, format!("field access '.{}' on non-struct type {:?}", fname, bty));
            }
            check_expr_safety(ctx, base);
        }
        Expr::StructLit(name, fields) => {
            let decl_opt = ctx.structs.get(name).map(|(d, _, _)| d.clone());
            match decl_opt {
                Some(decl) => {
                    for (fname, fval) in fields {
                        if !decl.iter().any(|(n, _, _)| n == fname) {
                            err(ctx, format!("unknown field '{}' in struct literal '{}'", fname, name));
                        }
                        check_expr_safety(ctx, fval);
                    }
                    for (fname, _, _) in &decl {
                        if !fields.iter().any(|(n, _)| n == fname) {
                            err(ctx, format!("missing field '{}' in struct literal '{}'", fname, name));
                        }
                    }
                }
                None => err(ctx, format!("unknown struct '{}'", name)),
            }
        }
        Expr::Var(v) => {
            if !ctx.types.contains_key(v) {
                err(ctx, format!("use of undeclared variable '{}'", v));
            }
        }
        Expr::Call(name, args) => {
            for a in args {
                check_expr_safety(ctx, a);
            }
            if name != "len" && name != "cap" {
                match ctx.sigs.get(name) {
                    Some(sig) => {
                        if sig.params.len() != args.len() {
                            err(
                                ctx,
                                format!(
                                    "call to '{}' has {} argument(s) but expects {}",
                                    name,
                                    args.len(),
                                    sig.params.len()
                                ),
                            );
                        }
                    }
                    None => err(ctx, format!("call to unknown function '{}'", name)),
                }
            }
            if ctx.externs.contains(name) {
                check_ffi_call(ctx, name, args);
            }
        }
        Expr::Array(items) => {
            for it in items {
                check_expr_safety(ctx, it);
            }
        }
        _ => {}
    }
}

fn check_ffi_call(ctx: &mut Ctx, name: &str, args: &[Box<Expr>]) {
    let sig = match ctx.sigs.get(name) {
        Some(s) => s.clone(),
        None => return,
    };
    let mut capacity_checked = false;
    for (i, arg) in args.iter().enumerate() {
        let pty = match sig.params.get(i) {
            Some((_, t)) => t.clone(),
            None => continue,
        };
        match &pty {
            Ty::Ptr(..) | Ty::Ref(..) => {
                if let Err(m) = check_pointer_nonnull(ctx, arg, "FFI") {
                    err(ctx, m);
                    continue;
                }
                // capacity obligation for pointer arithmetic: &base[offset] with a len arg
                if let Expr::Un(UnOp::AddrOf, inner) = arg.as_ref() {
                    if let Expr::Index(base, offset) = inner.as_ref() {
                        // find a length-like argument among the other args
                        let mut len_arg: Option<Expr> = None;
                        for (j, a2) in args.iter().enumerate() {
                            if j == i {
                                continue;
                            }
                            let pname = sig.params.get(j).map(|(n, _)| n.as_str()).unwrap_or("");
                            if ["len", "n", "count", "size", "bytes"].contains(&pname) {
                                len_arg = Some(a2.as_ref().clone());
                                break;
                            }
                        }
                        let cap_expr = match base_type(ctx, base) {
                            Ty::Array(_, n) => Expr::Int(n as i64),
                            _ => Expr::Call("cap".to_string(), vec![Box::new(base.as_ref().clone())]),
                        };
                        if let Some(le) = len_arg {
                            let goal = Expr::Bin(
                                BinOp::LtE,
                                Box::new(Expr::Bin(
                                    BinOp::Add,
                                    Box::new(offset.as_ref().clone()),
                                    Box::new(le.clone()),
                                )),
                                Box::new(cap_expr.clone()),
                            );
                            if let Err(m) = check_bound(ctx, &goal, "FFI Capacity") {
                                err(ctx, m);
                            } else {
                                capacity_checked = true;
                                ctx.steps.push(format!(
                                    "[FFI Capacity] offset + len <= cap proven for call {}",
                                    name
                                ));
                            }
                        }
                    }
                }
            }
            Ty::Slice(_) => {
                if let Err(m) = check_pointer_nonnull(ctx, arg, "FFI slice") {
                    err(ctx, m);
                }
            }
            _ => {}
        }
    }
    // If the function carries a capacity contract and we call FFI with
    // pointer/slice arguments, re-prove the capacity contract at the boundary.
    let has_ptr = sig.params.iter().any(|(_, t)| t.is_ptr_like());
    if has_ptr && !capacity_checked {
        let caps: Vec<Expr> = ctx
            .assumptions
            .iter()
            .filter(|a| expr_str(a).contains("cap(") || expr_str(a).contains("len("))
            .cloned()
            .collect();
        for c in caps {
            if let Err(m) = check_formula(ctx, &c) {
                err(ctx, format!("FFI capacity contract failed: {}", m));
            } else {
                ctx.steps.push(format!(
                    "[FFI Capacity] boundary contract checked before call {}: {}",
                    name,
                    expr_str(&c)
                ));
            }
        }
    }
}

// ---------- statement / body checking ----------

fn err(ctx: &mut Ctx, msg: String) {
    ctx.errors.push(msg);
}

fn root_var(e: &Expr) -> Option<&str> {
    match e {
        Expr::Var(v) => Some(v),
        Expr::Field(b, _) | Expr::Index(b, _) => root_var(b),
        Expr::Un(UnOp::Deref, b) => root_var(b),
        _ => None,
    }
}

fn assigned_vars(stmts: &[Stmt], out: &mut Vec<String>) {
    for s in stmts {
        match s {
            Stmt::Assign(lhs, _) => {
                if let Some(v) = root_var(lhs) {
                    if !out.contains(&v.to_string()) {
                        out.push(v.to_string());
                    }
                }
            }
            Stmt::If(_, t, e) => {
                assigned_vars(t, out);
                if let Some(e) = e {
                    assigned_vars(e, out);
                }
            }
            Stmt::While(_, _, b) | Stmt::For(_, _, _, b) => assigned_vars(b, out),
            _ => {}
        }
    }
}

fn check_body(ctx: &mut Ctx, stmts: &[Stmt]) {
    for s in stmts {
        match s {
            Stmt::Let(n, ann, e) => {
                check_expr_safety(ctx, e);
                let ty = ann.clone().unwrap_or_else(|| infer_ty(ctx, e));
                ctx.types.insert(n.clone(), ty);
                ctx.env.insert(n.clone(), e.as_ref().clone());
            }
            Stmt::Assign(lhs, rhs) => {
                check_expr_safety(ctx, rhs);
                check_expr_safety(ctx, lhs);
                if let Expr::Var(v) = lhs.as_ref() {
                    if !ctx.types.contains_key(v) {
                        err(ctx, format!("assignment to undeclared variable '{}'", v));
                    } else {
                        let nv = subst_env(rhs, &ctx.env);
                        ctx.env.insert(v.clone(), nv);
                    }
                }
            }
            Stmt::Expr(e) => check_expr_safety(ctx, e),
            Stmt::Return(e) => check_expr_safety(ctx, e),
            Stmt::If(cond, then, els) => {
                check_expr_safety(ctx, cond);
                let saved_assumptions = ctx.assumptions.len();
                let env_before = ctx.env.clone();
                // then branch: assume condition
                ctx.assumptions.push(cond.clone());
                check_body(ctx, then);
                let mut changed = Vec::new();
                for (k, v) in &ctx.env {
                    if env_before.get(k) != Some(v) {
                        changed.push(k.clone());
                    }
                }
                ctx.assumptions.truncate(saved_assumptions);
                ctx.env = env_before.clone();
                // else branch: assume negated condition
                if let Some(e) = els {
                    if let Some(neg) = negate_formula(cond) {
                        ctx.assumptions.push(neg);
                    }
                    check_body(ctx, e);
                    for (k, v) in &ctx.env {
                        if env_before.get(k) != Some(v) && !changed.contains(k) {
                            changed.push(k.clone());
                        }
                    }
                    ctx.assumptions.truncate(saved_assumptions);
                    ctx.env = env_before;
                }
                for v in changed {
                    ctx.env.insert(v.clone(), Expr::Var(v));
                }
            }
            Stmt::While(cond, invs, body) => {
                // 1) entry: invariants must hold before the loop
                for inv in invs {
                    match prove_formula(ctx, inv) {
                        Ok(steps) => {
                            for st in steps {
                                ctx.steps.push(format!("[Invariant/Entry] {}", st));
                            }
                            ctx.steps.push(format!(
                                "[Invariant/Entry] proved {} on loop entry",
                                expr_str(inv)
                            ));
                        }
                        Err(m) => err(ctx, format!("loop invariant does not hold on entry: {} ({})", expr_str(inv), m)),
                    }
                }
                // 2) havoc variables modified by the loop body (sound loop rule)
                let mut changed: Vec<String> = Vec::new();
                assigned_vars(body, &mut changed);
                let pre_env = ctx.env.clone();
                for v in &changed {
                    ctx.env.insert(v.clone(), Expr::Var(v.clone()));
                }
                let saved = ctx.assumptions.len();
                let inv_havoc: Vec<Expr> = invs.iter().map(|i| subst_env(i, &ctx.env)).collect();
                for inv in &inv_havoc {
                    ctx.assumptions.push(inv.clone());
                }
                check_expr_safety(ctx, cond);
                let cond_havoc = subst_env(cond, &ctx.env);
                ctx.assumptions.push(cond_havoc.clone());
                let cond_inv = if let Some(diag) = interval_summary(ctx, &cond_havoc) {
                    format!("{} ({})", expr_str(&cond_havoc), diag)
                } else {
                    expr_str(&cond_havoc)
                };
                ctx.steps.push(format!(
                    "[Invariant/Inferred] loop condition assumed in body: {}",
                    cond_inv
                ));
                // 3) body under symbolic loop state
                check_body(ctx, body);
                let env_after = ctx.env.clone();
                // 4) preservation of explicit invariants
                ctx.env = HashMap::new();
                for inv in invs {
                    let inv_after = subst_env(inv, &env_after);
                    match prove_formula(ctx, &inv_after) {
                        Ok(steps) => {
                            for st in steps {
                                ctx.steps.push(format!("[Invariant/Preservation] {}", st));
                            }
                            ctx.steps.push(format!(
                                "[Invariant/Preservation] {} preserved by loop body",
                                expr_str(inv)
                            ));
                        }
                        Err(m) => err(
                            ctx,
                            format!(
                                "loop invariant not preserved: {} ({})",
                                expr_str(inv),
                                m
                            ),
                        ),
                    }
                }
                // 5) after loop: invariants hold, condition is false
                ctx.env = pre_env;
                for v in &changed {
                    ctx.env.insert(v.clone(), Expr::Var(v.clone()));
                }
                let post_env = ctx.env.clone();
                ctx.assumptions.truncate(saved);
                let inv_post: Vec<Expr> = invs.iter().map(|i| subst_env(i, &post_env)).collect();
                for inv in &inv_post {
                    ctx.assumptions.push(inv.clone());
                }
                if let Some(neg) = negate_formula(cond) {
                    let neg_post = subst_env(&neg, &post_env);
                    ctx.assumptions.push(neg_post.clone());
                    ctx.steps.push(format!(
                        "[Invariant/Exit] loop exit assumed: {}",
                        expr_str(&neg_post)
                    ));
                }
            }
            Stmt::For(v, iter, invs, body) => {
                check_expr_safety(ctx, iter);
                let elem_ty = match infer_ty(ctx, iter) {
                    Ty::Array(el, _) | Ty::Slice(el) => *el,
                    _ => Ty::I64,
                };
                for inv in invs {
                    match prove_formula(ctx, inv) {
                        Ok(steps) => {
                            for st in steps {
                                ctx.steps.push(format!("[Invariant/Entry] {}", st));
                            }
                            ctx.steps.push(format!(
                                "[Invariant/Entry] proved {} on for-loop entry",
                                expr_str(inv)
                            ));
                        }
                        Err(m) => err(ctx, format!("for-loop invariant does not hold on entry: {} ({})", expr_str(inv), m)),
                    }
                }
                let mut changed: Vec<String> = Vec::new();
                assigned_vars(body, &mut changed);
                let pre_env = ctx.env.clone();
                for c in &changed {
                    ctx.env.insert(c.clone(), Expr::Var(c.clone()));
                }
                ctx.types.insert(v.clone(), elem_ty);
                ctx.env.insert(v.clone(), Expr::Var(v.clone()));
                let saved = ctx.assumptions.len();
                let inv_havoc: Vec<Expr> = invs.iter().map(|i| subst_env(i, &ctx.env)).collect();
                for inv in &inv_havoc {
                    ctx.assumptions.push(inv.clone());
                }
                ctx.steps.push(format!(
                    "[Invariant/Inferred] for-loop variable {} ranges over {}",
                    v,
                    expr_str(iter)
                ));
                check_body(ctx, body);
                let env_after = ctx.env.clone();
                ctx.env = HashMap::new();
                for inv in invs {
                    let inv_after = subst_env(inv, &env_after);
                    match prove_formula(ctx, &inv_after) {
                        Ok(steps) => {
                            for st in steps {
                                ctx.steps.push(format!("[Invariant/Preservation] {}", st));
                            }
                            ctx.steps.push(format!(
                                "[Invariant/Preservation] {} preserved by for-loop body",
                                expr_str(inv)
                            ));
                        }
                        Err(m) => err(
                            ctx,
                            format!(
                                "for-loop invariant not preserved: {} ({})",
                                expr_str(inv),
                                m
                            ),
                        ),
                    }
                }
                ctx.env = pre_env;
                for c in &changed {
                    ctx.env.insert(c.clone(), Expr::Var(c.clone()));
                }
                ctx.env.insert(v.clone(), Expr::Var(v.clone()));
                let post_env = ctx.env.clone();
                ctx.assumptions.truncate(saved);
                let inv_post: Vec<Expr> = invs.iter().map(|i| subst_env(i, &post_env)).collect();
                for inv in &inv_post {
                    ctx.assumptions.push(inv.clone());
                }
            }

        }
    }
}

fn negate_formula(f: &Expr) -> Option<Expr> {
    match f {
        Expr::Bin(op, l, r) => {
            let neg = match op {
                BinOp::Lt => Some(BinOp::GtE),
                BinOp::LtE => Some(BinOp::Gt),
                BinOp::Gt => Some(BinOp::LtE),
                BinOp::GtE => Some(BinOp::Lt),
                BinOp::Eq => Some(BinOp::Ne),
                BinOp::Ne => Some(BinOp::Eq),
                _ => None,
            }?;
            Some(Expr::Bin(neg, l.clone(), r.clone()))
        }
        _ => None,
    }
}

// ---------- entry point ----------

pub fn verify(prog: &Program) -> VerifyReport {
    let mut report = VerifyReport { fns: Vec::new(), errors: Vec::new() };
    let layouts = compute_layouts(prog);
    let mut sigs: HashMap<String, Sig> = HashMap::new();
    for f in &prog.fns {
        sigs.insert(
            f.name.clone(),
            Sig { params: f.params.clone(), ret: f.ret.clone() },
        );
    }
    for e in &prog.externs {
        sigs.insert(
            e.name.clone(),
            Sig { params: e.params.clone(), ret: e.ret.clone() },
        );
    }
    let externs: HashSet<String> = prog.externs.iter().map(|e| e.name.clone()).collect();

    for f in &prog.fns {
        let mut ctx = Ctx {
            env: HashMap::new(),
            types: HashMap::new(),
            assumptions: Vec::new(),
            steps: Vec::new(),
            errors: Vec::new(),
            structs: layouts.clone(),
            sigs: sigs.clone(),
            externs: externs.clone(),
        };
        for (n, ty) in &f.params {
            ctx.env.insert(n.clone(), Expr::Var(n.clone()));
            ctx.types.insert(n.clone(), ty.clone());
        }
        for r in &f.requires {
            ctx.assumptions.push(r.clone());
            ctx.steps.push(format!("[Requires/Assume] {}", expr_str(r)));
        }
        check_body(&mut ctx, &f.body);

        // ensures: direct proof under assumptions, then equality substitutions
        for e in &f.ensures {
            let before_err = ctx.errors.len();
            match prove_formula(&ctx, e) {
                Ok(steps) => {
                    for s in steps {
                        ctx.steps.push(s);
                    }
                    ctx.steps.push(format!("[Ensures] proved {}", expr_str(e)));
                }
                Err(direct_err) => {
                    let mut proved = false;
                    let mut sub_steps: Vec<String> = Vec::new();
                    for r in &f.requires {
                        if let Expr::Bin(BinOp::Eq, l, rr) = r {
                            for (pat, rep) in [(l.as_ref(), rr.as_ref()), (rr.as_ref(), l.as_ref())] {
                                let e2 = subst_expr(e, pat, rep);
                                if let Ok(steps) = prove_formula(&ctx, &e2) {
                                    sub_steps.push(format!(
                                        "[Requires-Subst] {} by {} in ensures {}",
                                        expr_str(pat),
                                        expr_str(rep),
                                        expr_str(e)
                                    ));
                                    sub_steps.extend(steps);
                                    proved = true;
                                    break;
                                }
                            }
                        }
                        if proved {
                            break;
                        }
                    }
                    if proved {
                        for s in sub_steps {
                            ctx.steps.push(s);
                        }
                        ctx.steps.push(format!("[Ensures] proved {} (via substitution)", expr_str(e)));
                    } else {
                        err(&mut ctx, format!("ensures failed: {} ({})", expr_str(e), direct_err));
                    }
                }
            }
            let _ = before_err;
        }

        if !ctx.errors.is_empty() {
            for e in ctx.errors.drain(..) {
                report.errors.push(format!("{}: {}", f.name, e));
            }
            continue;
        }
        report.fns.push(FnProof {
            name: f.name.clone(),
            requires: f.requires.iter().map(|e| expr_str(e)).collect(),
            ensures: f.ensures.iter().map(|e| expr_str(e)).collect(),
            steps: ctx.steps,
        });
    }
    report
}
