// Polynomial symbolic representation + Sturm sequences for univariate
// polynomials (strict positivity / negativity decisions).
// Pure Rust.

use crate::ast::{BinOp, Expr, UnOp};
use std::collections::BTreeMap;

pub type Poly = BTreeMap<String, BTreeMap<u32, f64>>;

fn const_poly(c: f64) -> Poly {
    if c == 0.0 {
        return BTreeMap::new();
    }
    let mut m = BTreeMap::new();
    let mut d = BTreeMap::new();
    d.insert(0, c);
    m.insert(String::new(), d);
    m
}

fn var_poly(v: &str) -> Poly {
    let mut m = BTreeMap::new();
    let mut d = BTreeMap::new();
    d.insert(1, 1.0);
    m.insert(v.to_string(), d);
    m
}

fn poly_add(a: &Poly, b: &Poly) -> Poly {
    let mut out = a.clone();
    for (v, da) in b {
        let entry = out.entry(v.clone()).or_default();
        for (d, c) in da {
            let e = entry.entry(*d).or_insert(0.0);
            *e += c;
            if *e == 0.0 {
                entry.remove(d);
            }
        }
    }
    out
}

fn poly_neg(a: &Poly) -> Poly {
    let mut out = BTreeMap::new();
    for (v, da) in a {
        let mut nd = BTreeMap::new();
        for (d, c) in da {
            nd.insert(*d, -c);
        }
        if !nd.is_empty() {
            out.insert(v.clone(), nd);
        }
    }
    out
}

fn poly_sub(a: &Poly, b: &Poly) -> Poly {
    poly_add(a, &poly_neg(b))
}

fn poly_mul(a: &Poly, b: &Poly) -> Poly {
    let mut out: Poly = BTreeMap::new();
    for (va, da) in a {
        for (vb, db) in b {
            if va.is_empty() && vb.is_empty() {
                // constant * constant
                let c = da.values().sum::<f64>() * db.values().sum::<f64>();
                if c != 0.0 {
                    let entry = out.entry(String::new()).or_default();
                    *entry.entry(0).or_insert(0.0) += c;
                }
                continue;
            }
            let v = if va == vb {
                va.clone()
            } else if va.is_empty() {
                vb.clone()
            } else if vb.is_empty() {
                va.clone()
            } else {
                let (x, y) = if va <= vb { (va.clone(), vb.clone()) } else { (vb.clone(), va.clone()) };
                format!("({}.{})", x, y)
            };
            let mut res = BTreeMap::new();
            for (da_deg, ca) in da {
                for (db_deg, cb) in db {
                    let deg = da_deg + db_deg;
                    *res.entry(deg).or_insert(0.0) += ca * cb;
                }
            }
            if !res.is_empty() {
                let entry = out.entry(v.clone()).or_default();
                for (deg, c) in res {
                    let e = entry.entry(deg).or_insert(0.0);
                    *e += c;
                    if *e == 0.0 {
                        entry.remove(&deg);
                    }
                }
                if entry.is_empty() {
                    out.remove(&v);
                }
            }
        }
    }
    out
}

pub fn poly_from_expr(e: &Expr) -> Option<Poly> {
    match e {
        Expr::Int(c) => Some(const_poly(*c as f64)),
        Expr::Var(v) => Some(var_poly(v)),
        Expr::Bin(op, l, r) => {
            if !matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul) {
                return None;
            }
            let a = poly_from_expr(l)?;
            let b = poly_from_expr(r)?;
            match op {
                BinOp::Add => Some(poly_add(&a, &b)),
                BinOp::Sub => Some(poly_sub(&a, &b)),
                BinOp::Mul => Some(poly_mul(&a, &b)),
                _ => None,
            }
        }
        Expr::Un(UnOp::Neg, e) => {
            let a = poly_from_expr(e)?;
            let zero = const_poly(0.0);
            Some(poly_sub(&zero, &a))
        }
        _ => None,
    }
}

fn poly_is_zero(p: &Poly) -> bool {
    p.is_empty()
}

// ---- univariate polynomial helpers (coeffs[d] = coefficient of x^d) ----

fn trim(v: &mut Vec<f64>) {
    while v.len() > 0 && v[v.len() - 1] == 0.0 {
        v.pop();
    }
}

fn poly_deriv(p: &[f64]) -> Vec<f64> {
    let mut d = Vec::new();
    for i in 1..p.len() {
        d.push(i as f64 * p[i]);
    }
    trim(&mut d);
    d
}

fn poly_rem(a: &[f64], b: &[f64]) -> Vec<f64> {
    // a mod b, coefficients low->high
    let mut r = a.to_vec();
    if b.len() <= 1 {
        return Vec::new();
    }
    let db = b.len() - 1;
    while r.len() - 1 >= db && r.len() > 0 {
        let dr = r.len() - 1;
        if dr < db {
            break;
        }
        let factor = r[dr] / b[db];
        if factor == 0.0 {
            break;
        }
        for i in 0..=db {
            r[i + (dr - db)] -= factor * b[i];
        }
        trim(&mut r);
    }
    r
}

fn poly_neg_sequence(p: &[f64]) -> Vec<f64> {
    p.iter().map(|c| -c).collect()
}

pub fn sturm_root_count(coeffs: &[f64]) -> usize {
    // coeffs: low->high, must have length >= 2 (degree >= 1)
    let mut seq: Vec<Vec<f64>> = Vec::new();
    let p0 = coeffs.to_vec();
    let p1 = poly_deriv(&p0);
    if p1.is_empty() {
        return 0;
    }
    seq.push(p0);
    seq.push(p1);
    while seq.len() >= 2 {
        let a = seq[seq.len() - 2].clone();
        let b = seq[seq.len() - 1].clone();
        let mut r = poly_neg_sequence(&poly_rem(&a, &b));
        trim(&mut r);
        if r.is_empty() {
            break;
        }
        if r.len() <= 1 {
            seq.push(r);
            break;
        }
        seq.push(r);
    }
    // signs at +inf and -inf
    let sign_at = |p: &[f64], at_neg: bool| -> Vec<i8> {
        if p.is_empty() {
            return vec![0];
        }
        let d = p.len() - 1;
        let lead = if p[d] > 0.0 { 1i8 } else { -1i8 };
        if at_neg && d % 2 == 1 {
            return vec![-lead];
        }
        vec![lead]
    };
    let variations = |s: &[Vec<i8>]| -> usize {
        let mut count = 0;
        let mut last = 0i8;
        for p in s {
            for &v in p {
                if v == 0 {
                    continue;
                }
                if last != 0 && v != last {
                    count += 1;
                }
                last = v;
            }
        }
        count
    };
    let neg: Vec<Vec<i8>> = seq.iter().map(|p| sign_at(p, true)).collect();
    let pos: Vec<Vec<i8>> = seq.iter().map(|p| sign_at(p, false)).collect();
    let vn = variations(&neg);
    let vp = variations(&pos);
    if vn > vp {
        vn - vp
    } else {
        0
    }
}

pub fn poly_univariate(p: &Poly) -> Option<Vec<f64>> {
    // A univariate polynomial may carry a constant term (key "").
    let vars: Vec<&String> = p.keys().filter(|k| !k.is_empty()).collect();
    if vars.len() > 1 {
        return None;
    }
    let var = vars.first().map(|s| s.as_str());
    let maxdeg = p.values().flat_map(|d| d.keys().cloned().collect::<Vec<u32>>()).max().unwrap_or(0);
    let mut coeffs = vec![0.0; (maxdeg + 1) as usize];
    for (v, da) in p {
        if var.map(|x| x == v || v.is_empty()).unwrap_or(true) {
            for (d, c) in da {
                coeffs[*d as usize] = *c;
            }
        }
    }
    trim(&mut coeffs);
    Some(coeffs)
}

/// Strictly positive for all real x (univariate case).
pub fn strictly_positive(p: &Poly) -> Option<bool> {
    if poly_is_zero(p) {
        return Some(false);
    }
    let coeffs = poly_univariate(p)?;
    if coeffs.is_empty() {
        return None;
    }
    if coeffs.len() <= 1 {
        return Some(coeffs[0] > 0.0);
    }
    let lead = coeffs[coeffs.len() - 1];
    if lead <= 0.0 {
        return Some(false);
    }
    let roots = sturm_root_count(&coeffs);
    if roots > 0 {
        return Some(false);
    }
    Some(true)
}

/// Strictly negative for all real x: check positivity of -p.
pub fn strictly_negative(p: &Poly) -> Option<bool> {
    let neg = poly_neg(p);
    strictly_positive(&neg)
}

/// Compare two polynomial expressions: returns Some(1) if left > right,
/// Some(-1) if left < right, Some(0) if equal, None if unsupported.
pub fn compare_polys(a: &Expr, b: &Expr) -> Option<i32> {
    let pa = poly_from_expr(a)?;
    let pb = poly_from_expr(b)?;
    let diff = poly_sub(&pa, &pb);
    if poly_is_zero(&diff) {
        return Some(0);
    }
    if strictly_positive(&diff)? {
        Some(1)
    } else if strictly_negative(&diff)? {
        Some(-1)
    } else {
        None
    }
}

/// Structural equality of two polynomial normal forms.
pub fn poly_equal(a: &Poly, b: &Poly) -> bool {
    a == b
}

/// Human-readable polynomial (sum of monomials).
pub fn poly_to_string(p: &Poly) -> String {
    if p.is_empty() {
        return "0".to_string();
    }
    let mut parts: Vec<String> = Vec::new();
    for (v, da) in p {
        let mut terms: Vec<(u32, f64)> = da.iter().map(|(d, c)| (*d, *c)).collect();
        terms.sort_by(|a, b| b.0.cmp(&a.0));
        for (d, c) in terms {
            let var = v.clone();
            let s = if var.is_empty() || d == 0 {
                format!("{}", c)
            } else if d == 1 {
                format!("{}*{}", c, var)
            } else {
                format!("{}*{}^{}", c, var, d)
            };
            parts.push(s);
        }
    }
    parts.join(" + ")
}

/// Compare two polynomial expressions and return a structured diagnostic
/// (including the Sturm root count of the normalized difference).
pub fn compare_polys_detail(a: &Expr, b: &Expr) -> Option<(i32, String)> {
    let pa = poly_from_expr(a)?;
    let pb = poly_from_expr(b)?;
    let diff = poly_sub(&pa, &pb);
    if poly_is_zero(&diff) {
        return Some((0, "normalized difference is identically 0".to_string()));
    }
    let coeffs = poly_univariate(&diff)?;
    if coeffs.is_empty() {
        return None;
    }
    if coeffs.len() <= 1 {
        let c = coeffs[0];
        let msg = format!(
            "normalized difference = {} (degree 0, Sturm root count: 0)",
            c
        );
        return Some((if c > 0.0 { 1 } else { -1 }, msg));
    }
    let degree = coeffs.len() - 1;
    let roots = sturm_root_count(&coeffs);
    let msg = format!(
        "normalized difference = {} (degree {}, Sturm root count over (-inf,+inf): {})",
        poly_to_string(&diff),
        degree,
        roots
    );
    if strictly_positive(&diff)? {
        Some((1, msg))
    } else if strictly_negative(&diff)? {
        Some((-1, msg))
    } else {
        None
    }
}
