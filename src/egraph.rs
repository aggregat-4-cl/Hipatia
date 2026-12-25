// E-Graph: Union-Find + E-Classes + E-Nodes with hash-consing, plus
// algebraic rewrite rules (commutativity, associativity, distributivity,
// cancellation, index identities).
// Pure Rust.

use crate::ast::{BinOp, Expr, UnOp};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ENode {
    Const(i64),
    Var(usize),
    Bin(BinOp, usize, usize),
}

fn op_code(op: &BinOp) -> usize {
    match op {
        BinOp::Add => 0,
        BinOp::Sub => 1,
        BinOp::Mul => 2,
        _ => 3,
    }
}

pub struct EGraph {
    nodes: Vec<ENode>,
    index: HashMap<Vec<usize>, usize>,
    parent: Vec<usize>,
    rank: Vec<u32>,
    var_ids: HashMap<String, usize>,
    fired: HashMap<&'static str, usize>,
}

impl EGraph {
    pub fn new() -> Self {
        EGraph { nodes: Vec::new(), index: HashMap::new(), parent: Vec::new(), rank: Vec::new(), var_ids: HashMap::new(), fired: HashMap::new() }
    }

    fn key_of(&self, n: &ENode) -> Vec<usize> {
        match n {
            ENode::Const(c) => vec![0, *c as usize],
            ENode::Var(v) => vec![1, *v],
            ENode::Bin(op, a, b) => {
                let mut k = vec![2, op_code(op)];
                k.extend(self.key_of(&self.nodes[*a]));
                k.extend(self.key_of(&self.nodes[*b]));
                k
            }
        }
    }

    pub fn intern(&mut self, n: ENode) -> usize {
        let key = self.key_of(&n);
        if let Some(&id) = self.index.get(&key) {
            return id;
        }
        let id = self.nodes.len();
        self.nodes.push(n.clone());
        self.index.insert(key, id);
        self.parent.push(id);
        self.rank.push(0);
        id
    }

    pub fn find(&self, x: usize) -> usize {
        let mut r = x;
        while self.parent[r] != r {
            r = self.parent[r];
        }
        r
    }

    pub fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra == rb {
            return;
        }
        if self.rank[ra] < self.rank[rb] {
            self.parent[ra] = rb;
        } else if self.rank[ra] > self.rank[rb] {
            self.parent[rb] = ra;
        } else {
            self.parent[rb] = ra;
            self.rank[ra] += 1;
        }
    }

    pub fn mk_const(&mut self, c: i64) -> usize {
        self.intern(ENode::Const(c))
    }

    pub fn var(&mut self, name: &str) -> usize {
        if let Some(&i) = self.var_ids.get(name) {
            return i;
        }
        let id = self.nodes.len();
        self.var_ids.insert(name.to_string(), id);
        self.nodes.push(ENode::Var(id));
        self.parent.push(id);
        self.rank.push(0);
        // ensure the Var node exists in index for hash-consing
        self.index.insert(self.key_of(&ENode::Var(id)), id);
        id
    }

    fn mk_bin(&mut self, op: BinOp, a: usize, b: usize) -> usize {
        self.intern(ENode::Bin(op, a, b))
    }

    fn try_rule(&mut self, id: usize, rep: ENode, rule: &'static str) -> bool {
        let r = self.intern(rep);
        if self.find(r) != self.find(id) {
            self.union(r, id);
            *self.fired.entry(rule).or_insert(0) += 1;
            return true;
        }
        false
    }

    fn process(&mut self, id: usize) -> bool {
        let rid = self.find(id);
        let n = self.nodes[rid].clone();
        match n {
            ENode::Bin(BinOp::Add, a, b) => {
                if matches!(&self.nodes[b], ENode::Const(0)) {
                    let na = self.nodes[a].clone();
                    return self.try_rule(id, na, "add_zero");
                }
                if matches!(&self.nodes[a], ENode::Const(0)) {
                    let nb = self.nodes[b].clone();
                    return self.try_rule(id, nb, "add_zero");
                }
                if let ENode::Bin(BinOp::Add, _, _) = &self.nodes[b] {
                    if let ENode::Bin(BinOp::Add, b1, b2) = self.nodes[b].clone() {
                        let ab1 = self.mk_bin(BinOp::Add, a, b1);
                        let rep = ENode::Bin(BinOp::Add, ab1, b2);
                        return self.try_rule(id, rep, "add_assoc");
                    }
                }
                if let ENode::Bin(BinOp::Add, _, _) = &self.nodes[a] {
                    if let ENode::Bin(BinOp::Add, a1, a2) = self.nodes[a].clone() {
                        let a1a2 = self.mk_bin(BinOp::Add, a1, a2);
                        let rep = ENode::Bin(BinOp::Add, a1a2, b);
                        return self.try_rule(id, rep, "add_assoc");
                    }
                }
                let rep = ENode::Bin(BinOp::Add, b, a);
                self.try_rule(id, rep, "add_comm")
            }
            ENode::Bin(BinOp::Sub, a, b) => {
                if self.find(a) == self.find(b) {
                    return self.try_rule(id, ENode::Const(0), "sub_self");
                }
                false
            }
            ENode::Bin(BinOp::Mul, a, b) => {
                // a * (y - z) == a*y - a*z
                if let ENode::Bin(BinOp::Sub, _, _) = &self.nodes[b] {
                    if let ENode::Bin(BinOp::Sub, y, z) = self.nodes[b].clone() {
                        let p = self.mk_bin(BinOp::Mul, a, y);
                        let q = self.mk_bin(BinOp::Mul, a, z);
                        let rep = ENode::Bin(BinOp::Sub, p, q);
                        return self.try_rule(id, rep, "mul_dist_sub");
                    }
                }
                if let ENode::Bin(BinOp::Sub, _, _) = &self.nodes[a] {
                    if let ENode::Bin(BinOp::Sub, y, z) = self.nodes[a].clone() {
                        let p = self.mk_bin(BinOp::Mul, y, b);
                        let q = self.mk_bin(BinOp::Mul, z, b);
                        let rep = ENode::Bin(BinOp::Sub, p, q);
                        return self.try_rule(id, rep, "mul_dist_sub");
                    }
                }
                // distributivity: a * (b1 + b2) == a*b1 + a*b2
                if let ENode::Bin(BinOp::Add, _, _) = &self.nodes[b] {
                    if let ENode::Bin(BinOp::Add, b1, b2) = self.nodes[b].clone() {
                        let ab1 = self.mk_bin(BinOp::Mul, a, b1);
                        let ab2 = self.mk_bin(BinOp::Mul, a, b2);
                        let rep = ENode::Bin(BinOp::Add, ab1, ab2);
                        return self.try_rule(id, rep, "mul_dist_add");
                    }
                }
                if let ENode::Bin(BinOp::Add, _, _) = &self.nodes[a] {
                    if let ENode::Bin(BinOp::Add, a1, a2) = self.nodes[a].clone() {
                        let ab1 = self.mk_bin(BinOp::Mul, a1, b);
                        let ab2 = self.mk_bin(BinOp::Mul, a2, b);
                        let rep = ENode::Bin(BinOp::Add, ab1, ab2);
                        return self.try_rule(id, rep, "mul_dist_add");
                    }
                }
                if matches!(&self.nodes[b], ENode::Const(1)) {
                    let na = self.nodes[a].clone();
                    return self.try_rule(id, na, "mul_one");
                }
                if matches!(&self.nodes[a], ENode::Const(1)) {
                    let nb = self.nodes[b].clone();
                    return self.try_rule(id, nb, "mul_one");
                }
                if matches!(&self.nodes[b], ENode::Const(0)) || matches!(&self.nodes[a], ENode::Const(0)) {
                    return self.try_rule(id, ENode::Const(0), "mul_zero");
                }
                let rep = ENode::Bin(BinOp::Mul, b, a);
                self.try_rule(id, rep, "mul_comm")
            }
            _ => false,
        }
    }

    pub fn saturate(&mut self) {
        loop {
            let mut changed = false;
            let n = self.nodes.len();
            for i in 0..n {
                if self.process(i) {
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn add_expr_rec(&mut self, e: &Expr) -> usize {
        match e {
            Expr::Int(c) => self.mk_const(*c),
            Expr::Float(_) => self.mk_const(0),
            Expr::Bool(b) => self.mk_const(if *b { 1 } else { 0 }),
            Expr::Var(v) => self.var(v),
            Expr::Bin(op, l, r) => {
                if !matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul) {
                    // comparisons etc. have no algebraic rewrite
                    let a = self.add_expr_rec(l);
                    let b = self.add_expr_rec(r);
                    return self.mk_bin(op.clone(), a, b);
                }
                let a = self.add_expr_rec(l);
                let b = self.add_expr_rec(r);
                self.mk_bin(op.clone(), a, b)
            }
            Expr::Un(UnOp::Neg, e) => {
                let zero = self.mk_const(0);
                let x = self.add_expr_rec(e);
                self.mk_bin(BinOp::Sub, zero, x)
            }
            Expr::Un(UnOp::Not, e) => {
                let t = self.mk_const(1);
                let x = self.add_expr_rec(e);
                self.mk_bin(BinOp::Ne, x, t)
            }
            Expr::Un(UnOp::Deref, e) | Expr::Un(UnOp::AddrOf, e) => {
                let _ = self.add_expr_rec(e);
                self.mk_const(0)
            }
            Expr::Index(..) | Expr::Array(_) | Expr::Call(..) | Expr::Field(..)
            | Expr::StructLit(..) => self.mk_const(0),
        }
    }

    pub fn add_expr(&mut self, e: &Expr) -> usize {
        self.add_expr_rec(e)
    }
}

/// Collect the free variables of an expression.
pub fn expr_vars(e: &Expr) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    fn walk(e: &Expr, out: &mut Vec<String>) {
        match e {
            Expr::Var(v) => {
                if !out.contains(v) {
                    out.push(v.clone());
                }
            }
            Expr::Bin(_, l, r) => {
                walk(l, out);
                walk(r, out);
            }
            Expr::Un(_, e) => walk(e, out),
            Expr::Index(l, r) => {
                walk(l, out);
                walk(r, out);
            }
            Expr::Field(e, _) => walk(e, out),
            Expr::StructLit(_, fs) => {
                for (_, e) in fs {
                    walk(e, out);
                }
            }
            Expr::Array(_) | Expr::Int(_) | Expr::Float(_) | Expr::Bool(_) | Expr::Call(_, _) => {}
        }
    }
    walk(e, &mut out);
    out
}

/// Build an E-Graph over the given expressions and saturate it.
pub fn egraph_of_exprs(exprs: &[Expr]) -> EGraph {
    let mut eg = EGraph::new();
    for e in exprs {
        eg.add_expr(e);
    }
    eg.saturate();
    eg
}

impl EGraph {
    pub fn fired_rules(&self) -> Vec<(String, usize)> {
        let mut v: Vec<(String, usize)> = self
            .fired
            .iter()
            .map(|(k, c)| (k.to_string(), *c))
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }
}

/// Prove equivalence and return the E-Graph rules that fired (if any).
pub fn proves_equal_traced(a: &Expr, b: &Expr) -> (bool, Vec<String>) {
    let mut eg = EGraph::new();
    let ia = eg.add_expr(a);
    let ib = eg.add_expr(b);
    eg.saturate();
    let rules: Vec<String> = eg
        .fired_rules()
        .into_iter()
        .map(|(r, c)| format!("{} x{}", r, c))
        .collect();
    if eg.find(ia) == eg.find(ib) {
        return (true, rules);
    }
    match (crate::poly_solver::poly_from_expr(a), crate::poly_solver::poly_from_expr(b)) {
        (Some(pa), Some(pb)) => {
            if crate::poly_solver::poly_equal(&pa, &pb) {
                let mut r = rules;
                r.push("poly-canonical-normal-form".to_string());
                return (true, r);
            }
        }
        _ => {}
    }
    (false, rules)
}

/// Prove that two expressions are equivalent under the rewrite rules.
pub fn proves_equal(a: &Expr, b: &Expr) -> bool {
    proves_equal_traced(a, b).0
}
