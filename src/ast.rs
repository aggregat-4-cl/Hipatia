// AST definitions for the Rattle (.rt) subset accepted by hipatia.
// Pure Rust, no external crates. Credits: Aggregat 4 (Chile).

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    U8, U16, U32, U64, I8, I16, I32, I64, F32, F64, Bool, Usize,
    /// `&T`
    Ref(Box<Ty>),
    /// `&[T]`
    Slice(Box<Ty>),
    /// `*const T` / `*mut T`
    Ptr(Box<Ty>, bool),
    /// `[T; N]`
    Array(Box<Ty>, usize),
    /// User-defined struct.
    Struct(String),
}

impl Ty {
    pub fn is_float(&self) -> bool {
        matches!(self, Ty::F32 | Ty::F64)
    }
    pub fn is_ptr_like(&self) -> bool {
        matches!(self, Ty::Ptr(..) | Ty::Ref(..) | Ty::Slice(..))
    }
    pub fn size_align(&self, structs: &std::collections::HashMap<String, (Vec<(String, Ty, usize)>, usize, usize)>) -> (usize, usize) {
        match self {
            Ty::U8 | Ty::I8 | Ty::Bool => (1, 1),
            Ty::U16 | Ty::I16 => (2, 2),
            Ty::U32 | Ty::I32 | Ty::F32 => (4, 4),
            Ty::U64 | Ty::I64 | Ty::F64 | Ty::Usize | Ty::Ptr(..) | Ty::Ref(..) => (8, 8),
            Ty::Slice(_) => (16, 8),
            Ty::Array(e, n) => {
                let (es, ea) = e.size_align(structs);
                (es * (*n).max(1), ea.max(1))
            }
            Ty::Struct(n) => match structs.get(n) {
                Some((_, size, align)) => (*size, *align),
                None => (8, 8),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum BinOp {
    Add, Sub, Mul, Div, Rem,
    Eq, Ne, Lt, LtE, Gt, GtE,
    And, Or,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum UnOp {
    Not,
    Neg,
    /// `*p` (dereference)
    Deref,
    /// `&e` (address-of)
    AddrOf,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Expr {
    Int(i64),
    Float(u64), // bit pattern of the literal (f64 bits; coerced to f32 on codegen)
    Bool(bool),
    Var(String),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    Un(UnOp, Box<Expr>),
    Index(Box<Expr>, Box<Expr>),
    Array(Vec<Box<Expr>>),
    Call(String, Vec<Box<Expr>>),
    Field(Box<Expr>, String),
    StructLit(String, Vec<(String, Box<Expr>)>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stmt {
    /// `let name [: ty] = expr`
    Let(String, Option<Ty>, Box<Expr>),
    /// `lhs = rhs` (var, field, index or deref assignment)
    Assign(Box<Expr>, Box<Expr>),
    Expr(Box<Expr>),
    If(Expr, Vec<Stmt>, Option<Vec<Stmt>>),
    /// `while (cond) [invariant { ... }] { body }`
    While(Box<Expr>, Vec<Expr>, Vec<Stmt>),
    /// `for v in iter [invariant { ... }] { body }`
    For(String, Box<Expr>, Vec<Expr>, Vec<Stmt>),
    Return(Box<Expr>),
}

#[derive(Clone, Debug)]
pub struct Fn {
    pub name: String,
    pub params: Vec<(String, Ty)>,
    pub ret: Option<Ty>,
    pub requires: Vec<Expr>,
    pub ensures: Vec<Expr>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub struct ExternDecl {
    pub name: String,
    pub params: Vec<(String, Ty)>,
    pub ret: Option<Ty>,
}

#[derive(Clone, Debug)]
pub struct StructDef {
    pub name: String,
    pub fields: Vec<(String, Ty)>,
}

#[derive(Clone, Debug)]
pub struct Program {
    pub structs: Vec<StructDef>,
    pub fns: Vec<Fn>,
    pub externs: Vec<ExternDecl>,
}

/// A verification step (a recorded logical/algebraic fact).
#[derive(Clone, Debug)]
pub struct ProofStep {
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct FnProof {
    pub name: String,
    pub requires: Vec<String>,
    pub ensures: Vec<String>,
    pub steps: Vec<ProofStep>,
}

#[derive(Clone, Debug, Default)]
pub struct VerifyReport {
    pub fns: Vec<FnProof>,
    pub errors: Vec<String>,
}
