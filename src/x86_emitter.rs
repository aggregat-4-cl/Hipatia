// x86-64 code generator (System V AMD64 ABI) and machine-code encoder.
// Native integer + IEEE-754 f32/f64 (XMM0..XMM15), structs with aligned
// field offsets, pointers, slices, arrays and FFI.
// Pure Rust, no external crates. Credits: Aggregat 4 (Chile).

use crate::ast::{BinOp, Expr, Fn, Program, Stmt, Ty, UnOp};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reg {
    Rax, Rcx, Rdx, Rbx, Rsp, Rbp, Rsi, Rdi,
    R8, R9, R10, R11, R12, R13, R14, R15,
}

impl Reg {
    pub fn idx(self) -> u8 {
        match self {
            Reg::Rax => 0, Reg::Rcx => 1, Reg::Rdx => 2, Reg::Rbx => 3,
            Reg::Rsp => 4, Reg::Rbp => 5, Reg::Rsi => 6, Reg::Rdi => 7,
            Reg::R8 => 8, Reg::R9 => 9, Reg::R10 => 10, Reg::R11 => 11,
            Reg::R12 => 12, Reg::R13 => 13, Reg::R14 => 14, Reg::R15 => 15,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cc {
    Je, Jne, Jl, Jle, Jg, Jge,
    Ja, Jae, Jb, Jbe,
}

impl Cc {
    pub fn for_op(op: &BinOp) -> Option<Cc> {
        match op {
            BinOp::Eq => Some(Cc::Je), BinOp::Ne => Some(Cc::Jne),
            BinOp::Lt => Some(Cc::Jl), BinOp::LtE => Some(Cc::Jle),
            BinOp::Gt => Some(Cc::Jg), BinOp::GtE => Some(Cc::Jge),
            _ => None,
        }
    }
    pub fn for_op_float(op: &BinOp) -> Option<Cc> {
        match op {
            BinOp::Eq => Some(Cc::Je), BinOp::Ne => Some(Cc::Jne),
            BinOp::Lt => Some(Cc::Jb), BinOp::LtE => Some(Cc::Jbe),
            BinOp::Gt => Some(Cc::Ja), BinOp::GtE => Some(Cc::Jae),
            _ => None,
        }
    }
    pub fn invert(self) -> Cc {
        match self {
            Cc::Je => Cc::Jne, Cc::Jne => Cc::Je,
            Cc::Jl => Cc::Jge, Cc::Jge => Cc::Jl,
            Cc::Jle => Cc::Jg, Cc::Jg => Cc::Jle,
            Cc::Ja => Cc::Jbe, Cc::Jbe => Cc::Ja,
            Cc::Jae => Cc::Jb, Cc::Jb => Cc::Jae,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Inst {
    PushRbp,
    MovRbpRsp,
    SubRsp(i32),
    AddRsp(i32),
    Leave,
    Ret,
    MovImm(Reg, i64),
    MovReg(Reg, Reg),
    AddRR(Reg, Reg),
    SubRR(Reg, Reg),
    MulRR(Reg, Reg),
    AndRR(Reg, Reg),
    OrRR(Reg, Reg),
    CmpRR(Reg, Reg),
    TestRR(Reg),
    Cqo,
    Idiv(Reg),
    Setcc(Cc, Reg),
    Jmp(String),
    Jcc(Cc, String),
    Call(String),
    Label(String),
    LeaLocal(Reg, i32),
    LeaIndex(Reg, Reg, Reg, u8, i32),
    LoadGp(Reg, Reg, i32),
    StoreGp(Reg, i32, Reg),
    LoadU8(Reg, Reg, i32),
    LoadU16(Reg, Reg, i32),
    LoadU32(Reg, Reg, i32),
    StoreU8(Reg, i32, Reg),
    StoreU16(Reg, i32, Reg),
    StoreU32(Reg, i32, Reg),
    LoadF32(u8, Reg, i32),
    StoreF32(Reg, i32, u8),
    LoadF64(u8, Reg, i32),
    StoreF64(Reg, i32, u8),
    MovXmm(u8, u8),
    MovqXmmGp(u8, Reg),
    MovqGpXmm(Reg, u8),
    FAdd(bool, u8, u8),
    FSub(bool, u8, u8),
    FMul(bool, u8, u8),
    FDiv(bool, u8, u8),
    Ucomi(bool, u8, u8),
    CvtSS2SD(u8, u8),
    CvtSD2SS(u8, u8),
    I2F(bool, u8, Reg),
}

fn cc_idx(cc: Cc) -> u8 {
    match cc {
        Cc::Je => 0x4, Cc::Jne => 0x5, Cc::Jl => 0xC, Cc::Jle => 0xE,
        Cc::Jg => 0xF, Cc::Jge => 0xD, Cc::Ja => 0x7, Cc::Jae => 0x3,
        Cc::Jb => 0x2, Cc::Jbe => 0x6,
    }
}

fn rex_bits(w: bool, r: u8, x: u8, b: u8) -> u8 {
    let mut v = 0x40u8;
    if w { v |= 0x08; }
    if r & 8 != 0 { v |= 0x04; }
    if x & 8 != 0 { v |= 0x02; }
    if b & 8 != 0 { v |= 0x01; }
    v
}

fn mem_extra(base: Reg) -> usize {
    if base.idx() & 7 == 4 { 1 } else { 0 }
}

fn push_mem(out: &mut Vec<u8>, reg_field: u8, base: Reg, disp: i32) {
    let rm = base.idx() & 7;
    if rm == 4 {
        out.push(0x80 | ((reg_field & 7) << 3) | 4);
        out.push(0x24); // scale=0, index=none(4), base=rsp/r12
        out.extend_from_slice(&disp.to_le_bytes());
    } else {
        out.push(0x80 | ((reg_field & 7) << 3) | rm);
        out.extend_from_slice(&disp.to_le_bytes());
    }
}

impl Inst {
    pub fn encode(&self, out: &mut Vec<u8>, labels: &HashMap<String, usize>) {
        match self {
            Inst::PushRbp => out.push(0x55),
            Inst::MovRbpRsp => { out.push(0x48); out.push(0x89); out.push(0xE5); }
            Inst::SubRsp(imm) => {
                out.push(0x48); out.push(0x81); out.push(0xEC);
                out.extend_from_slice(&imm.to_le_bytes());
            }
            Inst::AddRsp(imm) => {
                out.push(0x48); out.push(0x81); out.push(0xC4);
                out.extend_from_slice(&imm.to_le_bytes());
            }
            Inst::Leave => out.push(0xC9),
            Inst::Ret => out.push(0xC3),
            Inst::MovImm(r, v) => {
                out.push(rex_bits(true, 0, 0, r.idx()));
                out.push(0xB8 + (r.idx() & 7));
                out.extend_from_slice(&(*v as u64).to_le_bytes());
            }
            Inst::MovReg(dst, src) => {
                out.push(rex_bits(true, src.idx(), 0, dst.idx()));
                out.push(0x89);
                out.push(0xC0 | ((src.idx() & 7) << 3) | (dst.idx() & 7));
            }
            Inst::AddRR(dst, src) => {
                out.push(rex_bits(true, src.idx(), 0, dst.idx()));
                out.push(0x01);
                out.push(0xC0 | ((src.idx() & 7) << 3) | (dst.idx() & 7));
            }
            Inst::SubRR(dst, src) => {
                out.push(rex_bits(true, dst.idx(), 0, src.idx()));
                out.push(0x2B);
                out.push(0xC0 | ((dst.idx() & 7) << 3) | (src.idx() & 7));
            }
            Inst::MulRR(dst, src) => {
                out.push(rex_bits(true, dst.idx(), 0, src.idx()));
                out.push(0x0F); out.push(0xAF);
                out.push(0xC0 | ((dst.idx() & 7) << 3) | (src.idx() & 7));
            }
            Inst::AndRR(dst, src) => {
                out.push(rex_bits(true, src.idx(), 0, dst.idx()));
                out.push(0x21);
                out.push(0xC0 | ((src.idx() & 7) << 3) | (dst.idx() & 7));
            }
            Inst::OrRR(dst, src) => {
                out.push(rex_bits(true, src.idx(), 0, dst.idx()));
                out.push(0x09);
                out.push(0xC0 | ((src.idx() & 7) << 3) | (dst.idx() & 7));
            }
            Inst::CmpRR(a, b) => {
                out.push(rex_bits(true, a.idx(), 0, b.idx()));
                out.push(0x3B);
                out.push(0xC0 | ((a.idx() & 7) << 3) | (b.idx() & 7));
            }
            Inst::TestRR(r) => {
                out.push(rex_bits(true, r.idx(), 0, r.idx()));
                out.push(0x85);
                out.push(0xC0 | ((r.idx() & 7) << 3) | (r.idx() & 7));
            }
            Inst::Cqo => { out.push(0x48); out.push(0x99); }
            Inst::Idiv(r) => {
                out.push(rex_bits(true, 0, 0, r.idx()));
                out.push(0xF7);
                out.push(0xF8 | (r.idx() & 7));
            }
            Inst::Setcc(cc, r) => {
                out.push(0x40 | ((r.idx() >> 3) & 1));
                out.push(0x0F);
                out.push(0x90 + cc_idx(*cc));
                out.push(0xC0 | (r.idx() & 7));
            }
            Inst::Jmp(t) => {
                let target = labels.get(t).copied().unwrap_or(0);
                let here = out.len() as isize;
                out.push(0xE9);
                let rel = target as isize - (here + 5);
                out.extend_from_slice(&(rel as i32).to_le_bytes());
            }
            Inst::Jcc(cc, t) => {
                let target = labels.get(t).copied().unwrap_or(0);
                let here = out.len() as isize;
                out.push(0x0F);
                out.push(0x80 + cc_idx(*cc));
                let rel = target as isize - (here + 6);
                out.extend_from_slice(&(rel as i32).to_le_bytes());
            }
            Inst::Call(t) => {
                let target = labels.get(t).copied().unwrap_or(0);
                let here = out.len() as isize;
                out.push(0xE8);
                let rel = target as isize - (here + 5);
                out.extend_from_slice(&(rel as i32).to_le_bytes());
            }
            Inst::Label(_) => {}
            Inst::LeaLocal(dst, disp) => {
                out.push(rex_bits(true, dst.idx(), 0, 0));
                out.push(0x8D);
                out.push(0x80 | ((dst.idx() & 7) << 3) | 5);
                out.extend_from_slice(&disp.to_le_bytes());
            }
            Inst::LeaIndex(dst, base, index, scale, disp) => {
                out.push(rex_bits(true, dst.idx(), index.idx(), base.idx()));
                out.push(0x8D);
                out.push(0x80 | ((dst.idx() & 7) << 3) | 4);
                out.push(((scale & 3) << 6) | ((index.idx() & 7) << 3) | (base.idx() & 7));
                out.extend_from_slice(&disp.to_le_bytes());
            }
            Inst::LoadGp(dst, base, disp) => {
                out.push(rex_bits(true, dst.idx(), 0, base.idx()));
                out.push(0x8B);
                push_mem(out, dst.idx(), *base, *disp);
            }
            Inst::StoreGp(base, disp, src) => {
                out.push(rex_bits(true, src.idx(), 0, base.idx()));
                out.push(0x89);
                push_mem(out, src.idx(), *base, *disp);
            }
            Inst::LoadU8(dst, base, disp) => {
                out.push(rex_bits(true, dst.idx(), 0, base.idx()));
                out.push(0x0F); out.push(0xB6);
                push_mem(out, dst.idx(), *base, *disp);
            }
            Inst::LoadU16(dst, base, disp) => {
                out.push(rex_bits(true, dst.idx(), 0, base.idx()));
                out.push(0x0F); out.push(0xB7);
                push_mem(out, dst.idx(), *base, *disp);
            }
            Inst::LoadU32(dst, base, disp) => {
                out.push(rex_bits(false, dst.idx(), 0, base.idx()));
                out.push(0x8B);
                push_mem(out, dst.idx(), *base, *disp);
            }
            Inst::StoreU8(base, disp, src) => {
                out.push(rex_bits(false, src.idx(), 0, base.idx()));
                out.push(0x88);
                push_mem(out, src.idx(), *base, *disp);
            }
            Inst::StoreU16(base, disp, src) => {
                out.push(0x66);
                out.push(rex_bits(false, src.idx(), 0, base.idx()));
                out.push(0x89);
                push_mem(out, src.idx(), *base, *disp);
            }
            Inst::StoreU32(base, disp, src) => {
                out.push(rex_bits(false, src.idx(), 0, base.idx()));
                out.push(0x89);
                push_mem(out, src.idx(), *base, *disp);
            }
            Inst::LoadF32(xmm, base, disp) => {
                out.push(0xF3);
                if *xmm >= 8 || base.idx() >= 8 {
                    out.push(rex_bits(false, *xmm, 0, base.idx()));
                }
                out.push(0x0F); out.push(0x10);
                push_mem(out, *xmm, *base, *disp);
            }
            Inst::StoreF32(base, disp, xmm) => {
                out.push(0xF3);
                if *xmm >= 8 || base.idx() >= 8 {
                    out.push(rex_bits(false, *xmm, 0, base.idx()));
                }
                out.push(0x0F); out.push(0x11);
                push_mem(out, *xmm, *base, *disp);
            }
            Inst::LoadF64(xmm, base, disp) => {
                out.push(0xF2);
                if *xmm >= 8 || base.idx() >= 8 {
                    out.push(rex_bits(false, *xmm, 0, base.idx()));
                }
                out.push(0x0F); out.push(0x10);
                push_mem(out, *xmm, *base, *disp);
            }
            Inst::StoreF64(base, disp, xmm) => {
                out.push(0xF2);
                if *xmm >= 8 || base.idx() >= 8 {
                    out.push(rex_bits(false, *xmm, 0, base.idx()));
                }
                out.push(0x0F); out.push(0x11);
                push_mem(out, *xmm, *base, *disp);
            }
            Inst::MovXmm(dst, src) => {
                if *dst >= 8 || *src >= 8 {
                    out.push(rex_bits(false, *dst, 0, *src));
                }
                out.push(0x0F); out.push(0x28);
                out.push(0xC0 | ((dst & 7) << 3) | (src & 7));
            }
            Inst::MovqXmmGp(xmm, gp) => {
                out.push(0x66);
                out.push(rex_bits(true, *xmm, 0, gp.idx()));
                out.push(0x0F); out.push(0x6E);
                out.push(0xC0 | ((xmm & 7) << 3) | (gp.idx() & 7));
            }
            Inst::MovqGpXmm(gp, xmm) => {
                out.push(0x66);
                out.push(rex_bits(true, *xmm, 0, gp.idx()));
                out.push(0x0F); out.push(0x7E);
                out.push(0xC0 | ((xmm & 7) << 3) | (gp.idx() & 7));
            }
            Inst::FAdd(f64t, dst, src) => Self::enc_float_arith(*f64t, 0x58, *dst, *src, out),
            Inst::FSub(f64t, dst, src) => Self::enc_float_arith(*f64t, 0x5C, *dst, *src, out),
            Inst::FMul(f64t, dst, src) => Self::enc_float_arith(*f64t, 0x59, *dst, *src, out),
            Inst::FDiv(f64t, dst, src) => Self::enc_float_arith(*f64t, 0x5E, *dst, *src, out),
            Inst::Ucomi(f64t, a, b) => {
                if *f64t { out.push(0x66); }
                if *a >= 8 || *b >= 8 {
                    out.push(rex_bits(false, *a, 0, *b));
                }
                out.push(0x0F); out.push(0x2E);
                out.push(0xC0 | ((a & 7) << 3) | (b & 7));
            }
            Inst::CvtSS2SD(dst, src) => {
                out.push(0xF3);
                if *dst >= 8 || *src >= 8 { out.push(rex_bits(false, *dst, 0, *src)); }
                out.push(0x0F); out.push(0x5A);
                out.push(0xC0 | ((dst & 7) << 3) | (src & 7));
            }
            Inst::CvtSD2SS(dst, src) => {
                out.push(0xF2);
                if *dst >= 8 || *src >= 8 { out.push(rex_bits(false, *dst, 0, *src)); }
                out.push(0x0F); out.push(0x5A);
                out.push(0xC0 | ((dst & 7) << 3) | (src & 7));
            }
            Inst::I2F(f64t, xmm, gp) => {
                out.push(if *f64t { 0xF2 } else { 0xF3 });
                out.push(rex_bits(true, *xmm, 0, gp.idx()));
                out.push(0x0F); out.push(0x2A);
                out.push(0xC0 | ((xmm & 7) << 3) | (gp.idx() & 7));
            }
        }
    }

    fn enc_float_arith(f64t: bool, op: u8, dst: u8, src: u8, out: &mut Vec<u8>) {
        out.push(if f64t { 0xF2 } else { 0xF3 });
        if dst >= 8 || src >= 8 {
            out.push(rex_bits(false, dst, 0, src));
        }
        out.push(0x0F);
        out.push(op);
        out.push(0xC0 | ((dst & 7) << 3) | (src & 7));
    }
}

pub fn inst_size(inst: &Inst) -> usize {
    match inst {
        Inst::PushRbp | Inst::Leave | Inst::Ret => 1,
        Inst::MovRbpRsp | Inst::MovReg(..) | Inst::AddRR(..) | Inst::SubRR(..)
        | Inst::AndRR(..) | Inst::OrRR(..) | Inst::CmpRR(..) | Inst::TestRR(..)
        | Inst::Idiv(..) => 3,
        Inst::SubRsp(..) | Inst::AddRsp(..) => 7,
        Inst::MovImm(..) => 10,
        Inst::MulRR(..) => 4,
        Inst::Cqo => 2,
        Inst::Setcc(..) => 4,
        Inst::Jmp(..) => 5,
        Inst::Jcc(..) => 6,
        Inst::Call(..) => 5,
        Inst::Label(..) => 0,
        Inst::LeaLocal(..) => 7,
        Inst::LeaIndex(..) => 8,
        Inst::LoadGp(_, base, _) | Inst::StoreGp(base, _, _)
        | Inst::LoadU32(_, base, _) | Inst::StoreU32(base, _, _)
        | Inst::StoreU8(base, _, _) => 7 + mem_extra(*base),
        Inst::LoadU8(_, base, _) | Inst::LoadU16(_, base, _)
        | Inst::StoreU16(base, _, _) => 8 + mem_extra(*base),
        Inst::LoadF32(x, base, _) | Inst::StoreF32(base, _, x)
        | Inst::LoadF64(x, base, _) | Inst::StoreF64(base, _, x) => {
            let rex = if *x >= 8 || base.idx() >= 8 { 1 } else { 0 };
            8 + mem_extra(*base) + rex
        }
        Inst::MovXmm(dst, src) => 3 + if *dst >= 8 || *src >= 8 { 1 } else { 0 },
        Inst::MovqXmmGp(..) | Inst::MovqGpXmm(..) => 5,
        Inst::FAdd(_, d, s) | Inst::FSub(_, d, s) | Inst::FMul(_, d, s) | Inst::FDiv(_, d, s) => {
            4 + if *d >= 8 || *s >= 8 { 1 } else { 0 }
        }
        Inst::Ucomi(f64t, a, b) => {
            let prefix = if *f64t { 1 } else { 0 };
            let rex = if *a >= 8 || *b >= 8 { 1 } else { 0 };
            3 + prefix + rex
        }
        Inst::CvtSS2SD(d, s) | Inst::CvtSD2SS(d, s) => {
            4 + if *d >= 8 || *s >= 8 { 1 } else { 0 }
        }
        Inst::I2F(..) => 5,
    }
}

pub struct FnGen {
    pub name: String,
    pub insts: Vec<Inst>,
}

type Layouts = HashMap<String, (Vec<(String, Ty, usize)>, usize, usize)>;

fn align_up(x: usize, a: usize) -> usize {
    if a <= 1 { x } else { (x + a - 1) / a * a }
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

#[derive(Clone, Debug)]
struct Slot {
    /// Positive distance from rbp: storage starts at rbp - off.
    off: usize,
    ty: Ty,
}

fn disp_of(off: usize) -> i32 {
    -(off as i32)
}

fn is_float_ty(t: &Ty) -> bool {
    matches!(t, Ty::F32 | Ty::F64)
}

const GP_ARG_REGS: [Reg; 6] = [Reg::Rdi, Reg::Rsi, Reg::Rdx, Reg::Rcx, Reg::R8, Reg::R9];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Int,
    Sse,
}

#[derive(Clone, Debug)]
enum ArgLoc {
    /// Registers used for this argument, in eightbyte order. An index is
    /// relative to the argument register file for its class (GP or XMM).
    Regs(Vec<(usize, Class)>),
    /// Argument passed on the stack at `off` bytes above the return address.
    Stack { off: usize, size: usize },
}

#[derive(Clone, Debug)]
enum RetLoc {
    /// Return registers, in eightbyte order (GP: 0=rax,1=rdx; XMM: 0=xmm0,1=xmm1).
    Regs(Vec<(usize, Class)>),
    /// Aggregate returned through a hidden pointer (System V MEMORY class).
    Mem(usize),
}

fn is_aggregate(t: &Ty) -> bool {
    matches!(t, Ty::Struct(_) | Ty::Array(..))
}

fn mark_range(start: usize, end: usize, cls: u8, marks: &mut [u8]) {
    for b in start..end {
        let eb = b / 8;
        if eb < marks.len() {
            if cls == 2 {
                marks[eb] = 2;
            } else if marks[eb] == 0 {
                marks[eb] = 1;
            }
        }
    }
}

pub struct CodeGen {
    insts: Vec<Inst>,
    vars: HashMap<String, Slot>,
    frame_used: usize,
    label_count: usize,
    structs: Layouts,
    sigs: HashMap<String, (Vec<Ty>, Option<Ty>)>,
    ret_ty: Option<Ty>,
    ret_loc: RetLoc,
    sret_off: Option<usize>,
    fn_name: String,
    subrsp_idx: usize,
}

impl CodeGen {
    pub fn new(prog: &Program) -> Self {
        let mut sigs: HashMap<String, (Vec<Ty>, Option<Ty>)> = HashMap::new();
        for f in &prog.fns {
            sigs.insert(
                f.name.clone(),
                (f.params.iter().map(|(_, t)| t.clone()).collect(), f.ret.clone()),
            );
        }
        for e in &prog.externs {
            sigs.insert(
                e.name.clone(),
                (e.params.iter().map(|(_, t)| t.clone()).collect(), e.ret.clone()),
            );
        }
        CodeGen {
            insts: Vec::new(),
            vars: HashMap::new(),
            frame_used: 0,
            label_count: 0,
            structs: compute_layouts(prog),
            sigs,
            ret_ty: None,
            ret_loc: RetLoc::Regs(vec![(0, Class::Int)]),
            sret_off: None,
            fn_name: String::new(),
            subrsp_idx: 0,
        }
    }

    fn emit(&mut self, i: Inst) {
        self.insts.push(i);
    }

    fn new_label(&mut self) -> String {
        let n = format!("{}__L{}", self.fn_name, self.label_count);
        self.label_count += 1;
        n
    }

    fn alloc(&mut self, size: usize) -> usize {
        let sz = align_up(size.max(8), 8);
        self.frame_used += sz;
        self.frame_used
    }

    fn alloc_slot(&mut self, ty: &Ty) -> Slot {
        let sz = self.ty_size(ty);
        let off = self.alloc(sz);
        Slot { off, ty: ty.clone() }
    }

    fn ty_size(&self, ty: &Ty) -> usize {
        ty.size_align(&self.structs).0.max(1)
    }


    fn mark_ty(&self, ty: &Ty, base: usize, marks: &mut [u8]) {
        match ty {
            Ty::F32 | Ty::F64 => {
                let sz = self.ty_size(ty);
                mark_range(base, base + sz, 1, marks);
            }
            Ty::Struct(name) => {
                if let Some((fields, _, _)) = self.structs.get(name) {
                    for (_, fty, off) in fields {
                        self.mark_ty(fty, base + *off, marks);
                    }
                }
            }
            Ty::Array(e, n) => {
                let esz = self.ty_size(e);
                for i in 0..*n {
                    self.mark_ty(e, base + i * esz, marks);
                }
            }
            Ty::Slice(_) => mark_range(base, base + 16, 2, marks),
            _ => {
                let sz = self.ty_size(ty);
                mark_range(base, base + sz, 2, marks);
            }
        }
    }

    /// System V AMD64 aggregate classification. Returns one class per
    /// eightbyte for aggregates of at most 16 bytes, or `None` for MEMORY
    /// class (larger than 16 bytes).
    fn agg_chunks(&self, ty: &Ty) -> Option<Vec<Class>> {
        if matches!(ty, Ty::Slice(_)) {
            return Some(vec![Class::Int, Class::Int]);
        }
        let size = self.ty_size(ty);
        if size > 16 {
            return None;
        }
        let n = (size + 7) / 8;
        let mut marks = vec![0u8; n];
        self.mark_ty(ty, 0, &mut marks);
        Some(
            marks
                .into_iter()
                .map(|m| if m == 1 { Class::Sse } else { Class::Int })
                .collect(),
        )
    }

    /// If the return type is an aggregate in MEMORY class it is returned via
    /// a hidden pointer passed as the first integer argument.
    fn classify_ret(&self, ret: &Option<Ty>) -> RetLoc {
        match ret {
            Some(Ty::F32) | Some(Ty::F64) => RetLoc::Regs(vec![(0, Class::Sse)]),
            Some(t) if matches!(t, Ty::Slice(_)) || is_aggregate(t) => match self.agg_chunks(t) {
                Some(chunks) => {
                    let mut regs = Vec::new();
                    let mut gp = 0usize;
                    let mut xp = 0usize;
                    for c in chunks {
                        match c {
                            Class::Int => {
                                regs.push((gp, Class::Int));
                                gp += 1;
                            }
                            Class::Sse => {
                                regs.push((xp, Class::Sse));
                                xp += 1;
                            }
                        }
                    }
                    RetLoc::Regs(regs)
                }
                None => RetLoc::Mem(self.ty_size(t)),
            },
            _ => RetLoc::Regs(vec![(0, Class::Int)]),
        }
    }

    fn ret_uses_sret(&self, ret: &Option<Ty>) -> bool {
        matches!(self.classify_ret(ret), RetLoc::Mem(_))
    }

    /// Assign System V AMD64 locations to parameters, left to right, with
    /// GP/XMM register counters and a shared stack area for overflow.
    fn classify_args(&self, param_tys: &[Ty], ret: &Option<Ty>) -> (bool, Vec<ArgLoc>) {
        let sret = self.ret_uses_sret(ret);
        let mut gp = if sret { 1usize } else { 0usize };
        let mut xp = 0usize;
        let mut stack_off = 0usize;
        let mut locs = Vec::new();
        for ty in param_tys {
            if matches!(ty, Ty::F32 | Ty::F64) {
                if xp < 8 {
                    locs.push(ArgLoc::Regs(vec![(xp, Class::Sse)]));
                    xp += 1;
                } else {
                    locs.push(ArgLoc::Stack { off: stack_off, size: 8 });
                    stack_off += 8;
                }
                continue;
            }
            if matches!(ty, Ty::Slice(_)) {
                if gp + 2 <= 6 {
                    locs.push(ArgLoc::Regs(vec![(gp, Class::Int), (gp + 1, Class::Int)]));
                    gp += 2;
                } else {
                    locs.push(ArgLoc::Stack { off: stack_off, size: 16 });
                    stack_off += 16;
                }
                continue;
            }
            if is_aggregate(ty) {
                let size = self.ty_size(ty);
                match self.agg_chunks(ty) {
                    Some(chunks) => {
                        let need_gp = chunks.iter().filter(|c| **c == Class::Int).count();
                        let need_xmm = chunks.len() - need_gp;
                        if gp + need_gp <= 6 && xp + need_xmm <= 8 {
                            let mut regs = Vec::new();
                            for c in chunks {
                                match c {
                                    Class::Int => {
                                        regs.push((gp, Class::Int));
                                        gp += 1;
                                    }
                                    Class::Sse => {
                                        regs.push((xp, Class::Sse));
                                        xp += 1;
                                    }
                                }
                            }
                            locs.push(ArgLoc::Regs(regs));
                        } else {
                            let sz = align_up(size, 8);
                            locs.push(ArgLoc::Stack { off: stack_off, size: sz });
                            stack_off += sz;
                        }
                    }
                    None => {
                        let sz = align_up(size, 8);
                        locs.push(ArgLoc::Stack { off: stack_off, size: sz });
                        stack_off += sz;
                    }
                }
                continue;
            }
            if gp < 6 {
                locs.push(ArgLoc::Regs(vec![(gp, Class::Int)]));
                gp += 1;
            } else {
                locs.push(ArgLoc::Stack { off: stack_off, size: 8 });
                stack_off += 8;
            }
        }
        (sret, locs)
    }

    fn numeric_ty(&self, l: &Expr, r: &Expr) -> Ty {
        let lt = self.expr_ty(l);
        let rt = self.expr_ty(r);
        let l_lit = matches!(l, Expr::Float(_));
        let r_lit = matches!(r, Expr::Float(_));
        let lf64 = !l_lit && lt == Ty::F64;
        let rf64 = !r_lit && rt == Ty::F64;
        let lf32 = !l_lit && lt == Ty::F32;
        let rf32 = !r_lit && rt == Ty::F32;
        if lf64 || rf64 {
            Ty::F64
        } else if lf32 || rf32 {
            Ty::F32
        } else if l_lit || r_lit {
            Ty::F64
        } else {
            Ty::I64
        }
    }

    fn field_ty(&self, b: &Expr, f: &str) -> Ty {
        let base = self.expr_ty(b);
        let s = match base {
            Ty::Struct(s) => Some(s),
            Ty::Ptr(inner, _) | Ty::Ref(inner) => match inner.as_ref() {
                Ty::Struct(s) => Some(s.clone()),
                _ => None,
            },
            _ => None,
        };
        if let Some(s) = s {
            if let Some((fields, _, _)) = self.structs.get(&s) {
                if let Some((_, t, _)) = fields.iter().find(|(n, _, _)| n == f) {
                    return t.clone();
                }
            }
        }
        Ty::I64
    }

    fn expr_ty(&self, e: &Expr) -> Ty {
        match e {
            Expr::Int(_) => Ty::I64,
            Expr::Float(_) => Ty::F64,
            Expr::Bool(_) => Ty::Bool,
            Expr::Var(v) => self.vars.get(v).map(|s| s.ty.clone()).unwrap_or(Ty::I64),
            Expr::Bin(op, l, r) => match op {
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::LtE | BinOp::Gt
                | BinOp::GtE | BinOp::And | BinOp::Or => Ty::Bool,
                _ => self.numeric_ty(l, r),
            },
            Expr::Un(op, x) => match op {
                UnOp::Not => Ty::Bool,
                UnOp::Neg => match self.expr_ty(x) {
                    Ty::F32 => Ty::F32,
                    Ty::F64 => Ty::F64,
                    _ => Ty::I64,
                },
                UnOp::Deref => match self.expr_ty(x) {
                    Ty::Ptr(t, _) | Ty::Ref(t) => *t,
                    _ => Ty::I64,
                },
                UnOp::AddrOf => Ty::Ptr(Box::new(self.expr_ty(x)), false),
            },
            Expr::Index(b, _) => match self.expr_ty(b) {
                Ty::Array(t, _) | Ty::Slice(t) | Ty::Ptr(t, _) | Ty::Ref(t) => *t,
                _ => Ty::I64,
            },
            Expr::Array(items) => {
                let el = items
                    .first()
                    .map(|x| self.expr_ty(x))
                    .unwrap_or(Ty::I64);
                Ty::Array(Box::new(el), items.len())
            }
            Expr::Call(n, _) => {
                if n == "len" || n == "cap" {
                    Ty::Usize
                } else {
                    self.sigs
                        .get(n)
                        .and_then(|(_, r)| r.clone())
                        .unwrap_or(Ty::I64)
                }
            }
            Expr::Field(b, f) => self.field_ty(b, f),
            Expr::StructLit(n, _) => Ty::Struct(n.clone()),
        }
    }

    fn lea_slot_addr(&mut self, off: usize) -> Slot {
        let s = self.alloc_slot(&Ty::Usize);
        self.emit(Inst::LeaLocal(Reg::Rax, disp_of(off)));
        self.emit(Inst::StoreGp(Reg::Rbp, disp_of(s.off), Reg::Rax));
        s
    }

    fn copy_mem(&mut self, dst_base: Reg, dst_disp: i32, src_base: Reg, src_disp: i32, size: usize) {
        let mut off = 0usize;
        while off + 8 <= size {
            self.emit(Inst::LoadGp(Reg::Rax, src_base, src_disp + off as i32));
            self.emit(Inst::StoreGp(dst_base, dst_disp + off as i32, Reg::Rax));
            off += 8;
        }
        let rem = size - off;
        if rem >= 4 {
            self.emit(Inst::LoadU32(Reg::Rax, src_base, src_disp + off as i32));
            self.emit(Inst::StoreU32(dst_base, dst_disp + off as i32, Reg::Rax));
            off += 4;
        }
        if size - off >= 2 {
            self.emit(Inst::LoadU16(Reg::Rax, src_base, src_disp + off as i32));
            self.emit(Inst::StoreU16(dst_base, dst_disp + off as i32, Reg::Rax));
            off += 2;
        }
        for i in off..size {
            self.emit(Inst::LoadU8(Reg::Rax, src_base, src_disp + i as i32));
            self.emit(Inst::StoreU8(dst_base, dst_disp + i as i32, Reg::Rax));
        }
    }

    fn store_value_at(&mut self, base: Reg, disp: i32, val: &Slot, ty: &Ty) {
        let vd = disp_of(val.off);
        match ty {
            Ty::F32 => {
                self.emit(Inst::LoadF32(0, Reg::Rbp, vd));
                self.emit(Inst::StoreF32(base, disp, 0));
            }
            Ty::F64 => {
                self.emit(Inst::LoadF64(0, Reg::Rbp, vd));
                self.emit(Inst::StoreF64(base, disp, 0));
            }
            Ty::U8 | Ty::I8 | Ty::Bool => {
                self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, vd));
                self.emit(Inst::StoreU8(base, disp, Reg::Rax));
            }
            Ty::U16 | Ty::I16 => {
                self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, vd));
                self.emit(Inst::StoreU16(base, disp, Reg::Rax));
            }
            Ty::U32 | Ty::I32 => {
                self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, vd));
                self.emit(Inst::StoreU32(base, disp, Reg::Rax));
            }
            Ty::Struct(_) | Ty::Array(..) | Ty::Slice(_) => {
                let sz = self.ty_size(ty);
                self.copy_mem(base, disp, Reg::Rbp, vd, sz);
            }
            _ => {
                self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, vd));
                self.emit(Inst::StoreGp(base, disp, Reg::Rax));
            }
        }
    }

    fn load_value_from(&mut self, base: Reg, disp: i32, ty: &Ty) -> Slot {
        let res = self.alloc_slot(ty);
        let rd = disp_of(res.off);
        match ty {
            Ty::F32 => {
                self.emit(Inst::LoadF32(0, base, disp));
                self.emit(Inst::StoreF32(Reg::Rbp, rd, 0));
            }
            Ty::F64 => {
                self.emit(Inst::LoadF64(0, base, disp));
                self.emit(Inst::StoreF64(Reg::Rbp, rd, 0));
            }
            Ty::U8 | Ty::I8 | Ty::Bool => {
                self.emit(Inst::LoadU8(Reg::Rax, base, disp));
                self.emit(Inst::StoreGp(Reg::Rbp, rd, Reg::Rax));
            }
            Ty::U16 | Ty::I16 => {
                self.emit(Inst::LoadU16(Reg::Rax, base, disp));
                self.emit(Inst::StoreGp(Reg::Rbp, rd, Reg::Rax));
            }
            Ty::U32 | Ty::I32 => {
                self.emit(Inst::LoadU32(Reg::Rax, base, disp));
                self.emit(Inst::StoreGp(Reg::Rbp, rd, Reg::Rax));
            }
            Ty::Struct(_) | Ty::Array(..) | Ty::Slice(_) => {
                let sz = self.ty_size(ty);
                self.copy_mem(Reg::Rbp, rd, base, disp, sz);
            }
            _ => {
                self.emit(Inst::LoadGp(Reg::Rax, base, disp));
                self.emit(Inst::StoreGp(Reg::Rbp, rd, Reg::Rax));
            }
        }
        res
    }

    fn load_from_addr(&mut self, addr: &Slot, ty: &Ty) -> Slot {
        let ad = disp_of(addr.off);
        self.emit(Inst::LoadGp(Reg::R10, Reg::Rbp, ad));
        self.load_value_from(Reg::R10, 0, ty)
    }

    fn store_to_addr(&mut self, addr: &Slot, val: &Slot, ty: &Ty) {
        let ad = disp_of(addr.off);
        self.emit(Inst::LoadGp(Reg::R10, Reg::Rbp, ad));
        self.store_value_at(Reg::R10, 0, val, ty);
    }

    fn load_slot_f(&mut self, s: &Slot, xmm: u8, f64t: bool) {
        let d = disp_of(s.off);
        if f64t {
            self.emit(Inst::LoadF64(xmm, Reg::Rbp, d));
        } else {
            self.emit(Inst::LoadF32(xmm, Reg::Rbp, d));
        }
    }

    fn store_slot_f(&mut self, off: usize, xmm: u8, f64t: bool) {
        let d = disp_of(off);
        if f64t {
            self.emit(Inst::StoreF64(Reg::Rbp, d, xmm));
        } else {
            self.emit(Inst::StoreF32(Reg::Rbp, d, xmm));
        }
    }

    fn zero_slot(&mut self, off: usize, size: usize) {
        let n = align_up(size.max(8), 8);
        self.emit(Inst::MovImm(Reg::Rax, 0));
        for k in (0..n).step_by(8) {
            self.emit(Inst::StoreGp(Reg::Rbp, disp_of(off) + k as i32, Reg::Rax));
        }
    }

    fn gen_lvalue_addr(&mut self, e: &Expr) -> Slot {
        match e {
            Expr::Var(v) => {
                let off = self.vars.get(v).map(|s| s.off).unwrap_or(0);
                self.lea_slot_addr(off)
            }
            Expr::Un(UnOp::Deref, p) => self.gen_expr(p, None),
            Expr::Field(base, fname) => {
                let bty = self.expr_ty(base);
                let base_addr = match &bty {
                    Ty::Struct(_) => self.gen_lvalue_addr(base),
                    Ty::Ptr(..) | Ty::Ref(..) => self.gen_expr(base, None),
                    _ => self.gen_lvalue_addr(base),
                };
                let sname = match &bty {
                    Ty::Struct(s) => Some(s.clone()),
                    Ty::Ptr(i, _) | Ty::Ref(i) => match i.as_ref() {
                        Ty::Struct(s) => Some(s.clone()),
                        _ => None,
                    },
                    _ => None,
                };
                let foff = sname
                    .and_then(|s| self.structs.get(&s).cloned())
                    .and_then(|(fs, _, _)| fs.iter().find(|(n, _, _)| n == fname).map(|(_, _, o)| *o))
                    .unwrap_or(0);
                let res = self.alloc_slot(&Ty::Usize);
                self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(base_addr.off)));
                if foff != 0 {
                    self.emit(Inst::MovImm(Reg::R10, foff as i64));
                    self.emit(Inst::AddRR(Reg::Rax, Reg::R10));
                }
                self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                res
            }
            Expr::Index(base, idx) => {
                let bty = self.expr_ty(base);
                let elem_ty = match &bty {
                    Ty::Array(t, _) | Ty::Slice(t) | Ty::Ptr(t, _) | Ty::Ref(t) => (**t).clone(),
                    _ => Ty::I64,
                };
                let base_addr = match &bty {
                    Ty::Array(..) => match base.as_ref() {
                        Expr::Var(_) | Expr::Field(..) | Expr::Index(..) | Expr::Un(UnOp::Deref, _) => {
                            self.gen_lvalue_addr(base)
                        }
                        _ => {
                            let s = self.gen_expr(base, None);
                            self.lea_slot_addr(s.off)
                        }
                    },
                    Ty::Slice(_) => {
                        let s = self.gen_expr(base, None);
                        let a = self.alloc_slot(&Ty::Usize);
                        self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(s.off)));
                        self.emit(Inst::StoreGp(Reg::Rbp, disp_of(a.off), Reg::Rax));
                        a
                    }
                    Ty::Ptr(..) | Ty::Ref(..) => self.gen_expr(base, None),
                    _ => self.gen_expr(base, None),
                };
                let idx_val = self.gen_expr(idx, Some(&Ty::I64));
                let esz = self.ty_size(&elem_ty).max(1);
                let res = self.alloc_slot(&Ty::Usize);
                self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(base_addr.off)));
                self.emit(Inst::LoadGp(Reg::R10, Reg::Rbp, disp_of(idx_val.off)));
                match esz {
                    1 => self.emit(Inst::LeaIndex(Reg::Rax, Reg::Rax, Reg::R10, 0, 0)),
                    2 => self.emit(Inst::LeaIndex(Reg::Rax, Reg::Rax, Reg::R10, 1, 0)),
                    4 => self.emit(Inst::LeaIndex(Reg::Rax, Reg::Rax, Reg::R10, 2, 0)),
                    8 => self.emit(Inst::LeaIndex(Reg::Rax, Reg::Rax, Reg::R10, 3, 0)),
                    _ => {
                        self.emit(Inst::MovImm(Reg::R11, esz as i64));
                        self.emit(Inst::MulRR(Reg::R10, Reg::R11));
                        self.emit(Inst::AddRR(Reg::Rax, Reg::R10));
                    }
                }
                self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                res
            }
            _ => {
                let s = self.gen_expr(e, None);
                self.lea_slot_addr(s.off)
            }
        }
    }

    fn copy_slot_to_off(&mut self, val: &Slot, dst_off: usize, ty: &Ty) {
        let sz = align_up(self.ty_size(ty), 8);
        self.copy_mem(Reg::Rbp, disp_of(dst_off), Reg::Rbp, disp_of(val.off), sz);
    }

    fn gen_expr(&mut self, e: &Expr, want: Option<&Ty>) -> Slot {
        let want_ty = want.cloned();
        let v = self.gen_expr_raw(e, want);
        if let Some(w) = want_ty {
            if is_float_ty(&w) && is_float_ty(&v.ty) && w != v.ty {
                let to64 = w == Ty::F64;
                let res = self.alloc_slot(&w);
                self.load_slot_f(&v, 0, v.ty == Ty::F64);
                if to64 {
                    self.emit(Inst::CvtSS2SD(0, 0));
                } else {
                    self.emit(Inst::CvtSD2SS(0, 0));
                }
                self.store_slot_f(res.off, 0, to64);
                return res;
            }
            if is_float_ty(&w) && !is_float_ty(&v.ty) {
                let to64 = w == Ty::F64;
                let res = self.alloc_slot(&w);
                self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(v.off)));
                self.emit(Inst::I2F(to64, 0, Reg::Rax));
                self.store_slot_f(res.off, 0, to64);
                return res;
            }
        }
        v
    }

    fn gen_expr_raw(&mut self, e: &Expr, want: Option<&Ty>) -> Slot {
        let inferred = self.expr_ty(e);
        let ty = want.cloned().unwrap_or_else(|| inferred.clone());
        match e {
            Expr::Int(c) => {
                let res_ty = if is_float_ty(&ty) { ty.clone() } else { Ty::I64 };
                let raw: u64 = if res_ty == Ty::F32 {
                    (*c as f32).to_bits() as u64
                } else if res_ty == Ty::F64 {
                    (*c as f64).to_bits()
                } else {
                    *c as u64
                };
                self.emit(Inst::MovImm(Reg::Rax, raw as i64));
                let res = self.alloc_slot(&res_ty);
                self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                res
            }
            Expr::Float(bits) => {
                let f = f64::from_bits(*bits);
                let res_ty = if ty == Ty::F32 { Ty::F32 } else { Ty::F64 };
                let raw: u64 = if res_ty == Ty::F32 {
                    (f as f32).to_bits() as u64
                } else {
                    *bits
                };
                self.emit(Inst::MovImm(Reg::Rax, raw as i64));
                let res = self.alloc_slot(&res_ty);
                self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                res
            }
            Expr::Bool(b) => {
                self.emit(Inst::MovImm(Reg::Rax, if *b { 1 } else { 0 }));
                let res = self.alloc_slot(&Ty::Bool);
                self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                res
            }
            Expr::Var(v) => {
                if let Some(src) = self.vars.get(v).cloned() {
                    let res = self.alloc_slot(&src.ty);
                    self.copy_slot_to_off(&src, res.off, &src.ty);
                    res
                } else {
                    self.emit(Inst::MovImm(Reg::Rax, 0));
                    let res = self.alloc_slot(&Ty::I64);
                    self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                    res
                }
            }
            Expr::Un(UnOp::Neg, inner) => {
                let rty = if is_float_ty(&ty) {
                    ty.clone()
                } else if is_float_ty(&inferred) {
                    inferred.clone()
                } else {
                    Ty::I64
                };
                if is_float_ty(&rty) {
                    let f64t = rty == Ty::F64;
                    let v = self.gen_expr(inner, Some(&rty));
                    self.emit(Inst::MovImm(Reg::Rax, 0));
                    self.emit(Inst::MovqXmmGp(0, Reg::Rax));
                    self.load_slot_f(&v, 1, f64t);
                    self.emit(Inst::FSub(f64t, 0, 1));
                    let res = self.alloc_slot(&rty);
                    self.store_slot_f(res.off, 0, f64t);
                    res
                } else {
                    let v = self.gen_expr(inner, Some(&Ty::I64));
                    self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(v.off)));
                    self.emit(Inst::MovImm(Reg::R10, 0));
                    self.emit(Inst::SubRR(Reg::R10, Reg::Rax));
                    let res = self.alloc_slot(&Ty::I64);
                    self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::R10));
                    res
                }
            }
            Expr::Un(UnOp::Not, inner) => {
                let v = self.gen_expr(inner, Some(&Ty::I64));
                self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(v.off)));
                self.emit(Inst::MovImm(Reg::R10, 0));
                self.emit(Inst::CmpRR(Reg::Rax, Reg::R10));
                self.emit(Inst::MovImm(Reg::Rax, 0));
                self.emit(Inst::Setcc(Cc::Je, Reg::Rax));
                let res = self.alloc_slot(&Ty::I64);
                self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                res
            }
            Expr::Un(UnOp::AddrOf, inner) => {
                if matches!(&ty, Ty::Slice(_)) {
                    let inner_ty = self.expr_ty(inner);
                    let n = match &inner_ty {
                        Ty::Array(_, n) => *n,
                        _ => 0,
                    };
                    let addr = self.gen_lvalue_addr(inner);
                    let res = self.alloc_slot(&ty);
                    self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(addr.off)));
                    self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                    self.emit(Inst::MovImm(Reg::Rax, n as i64));
                    self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off) + 8, Reg::Rax));
                    res
                } else {
                    let addr = self.gen_lvalue_addr(inner);
                    let res = self.alloc_slot(&ty);
                    self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(addr.off)));
                    self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                    res
                }
            }
            Expr::Un(UnOp::Deref, inner) => {
                let elem_ty = match self.expr_ty(inner) {
                    Ty::Ptr(t, _) | Ty::Ref(t) => *t,
                    _ => Ty::I64,
                };
                let ptr = self.gen_expr(inner, None);
                self.load_from_addr(&ptr, &elem_ty)
            }
            Expr::Bin(op, l, r) => {
                match op {
                    BinOp::And | BinOp::Or => {
                        let ls = self.gen_expr(l, Some(&Ty::I64));
                        self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(ls.off)));
                        self.emit(Inst::MovImm(Reg::R10, 0));
                        self.emit(Inst::CmpRR(Reg::Rax, Reg::R10));
                        self.emit(Inst::MovImm(Reg::R11, 0));
                        self.emit(Inst::Setcc(Cc::Jne, Reg::R11));
                        let rs = self.gen_expr(r, Some(&Ty::I64));
                        self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(rs.off)));
                        self.emit(Inst::MovImm(Reg::R10, 0));
                        self.emit(Inst::CmpRR(Reg::Rax, Reg::R10));
                        self.emit(Inst::MovImm(Reg::R10, 0));
                        self.emit(Inst::Setcc(Cc::Jne, Reg::R10));
                        if matches!(op, BinOp::And) {
                            self.emit(Inst::AndRR(Reg::R11, Reg::R10));
                        } else {
                            self.emit(Inst::OrRR(Reg::R11, Reg::R10));
                        }
                        let res = self.alloc_slot(&Ty::I64);
                        self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::R11));
                        res
                    }
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::LtE | BinOp::Gt | BinOp::GtE => {
                        let op_ty = self.numeric_ty(l, r);
                        if is_float_ty(&op_ty) {
                            let f64t = op_ty == Ty::F64;
                            let ls = self.gen_expr(l, Some(&op_ty));
                            let rs = self.gen_expr(r, Some(&op_ty));
                            self.load_slot_f(&ls, 0, f64t);
                            self.load_slot_f(&rs, 1, f64t);
                            self.emit(Inst::Ucomi(f64t, 0, 1));
                            self.emit(Inst::MovImm(Reg::Rax, 0));
                            if let Some(cc) = Cc::for_op_float(op) {
                                self.emit(Inst::Setcc(cc, Reg::Rax));
                            }
                            let res = self.alloc_slot(&Ty::I64);
                            self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                            res
                        } else {
                            let ls = self.gen_expr(l, Some(&Ty::I64));
                            let rs = self.gen_expr(r, Some(&Ty::I64));
                            self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(ls.off)));
                            self.emit(Inst::LoadGp(Reg::R10, Reg::Rbp, disp_of(rs.off)));
                            self.emit(Inst::CmpRR(Reg::Rax, Reg::R10));
                            self.emit(Inst::MovImm(Reg::Rax, 0));
                            if let Some(cc) = Cc::for_op(op) {
                                self.emit(Inst::Setcc(cc, Reg::Rax));
                            }
                            let res = self.alloc_slot(&Ty::I64);
                            self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                            res
                        }
                    }
                    _ => {
                        let natural = self.numeric_ty(l, r);
                        let rty = if is_float_ty(&ty) {
                            ty.clone()
                        } else if is_float_ty(&natural) {
                            natural.clone()
                        } else {
                            Ty::I64
                        };
                        if is_float_ty(&rty) {
                            let f64t = rty == Ty::F64;
                            let ls = self.gen_expr(l, Some(&rty));
                            let rs = self.gen_expr(r, Some(&rty));
                            self.load_slot_f(&ls, 0, f64t);
                            self.load_slot_f(&rs, 1, f64t);
                            match op {
                                BinOp::Add => self.emit(Inst::FAdd(f64t, 0, 1)),
                                BinOp::Sub => self.emit(Inst::FSub(f64t, 0, 1)),
                                BinOp::Mul => self.emit(Inst::FMul(f64t, 0, 1)),
                                BinOp::Div => self.emit(Inst::FDiv(f64t, 0, 1)),
                                _ => {}
                            }
                            let res = self.alloc_slot(&rty);
                            self.store_slot_f(res.off, 0, f64t);
                            res
                        } else {
                            let ls = self.gen_expr(l, Some(&Ty::I64));
                            let rs = self.gen_expr(r, Some(&Ty::I64));
                            self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(ls.off)));
                            self.emit(Inst::LoadGp(Reg::R10, Reg::Rbp, disp_of(rs.off)));
                            match op {
                                BinOp::Add => self.emit(Inst::AddRR(Reg::Rax, Reg::R10)),
                                BinOp::Sub => self.emit(Inst::SubRR(Reg::Rax, Reg::R10)),
                                BinOp::Mul => self.emit(Inst::MulRR(Reg::Rax, Reg::R10)),
                                BinOp::Div | BinOp::Rem => {
                                    self.emit(Inst::Cqo);
                                    self.emit(Inst::Idiv(Reg::R10));
                                    if matches!(op, BinOp::Rem) {
                                        self.emit(Inst::MovReg(Reg::Rax, Reg::Rdx));
                                    }
                                }
                                _ => {}
                            }
                            let res = self.alloc_slot(&Ty::I64);
                            self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                            res
                        }
                    }
                }
            }
            Expr::Field(b, f) => {
                let fty = self.field_ty(b, f);
                let addr = self.gen_lvalue_addr(e);
                self.load_from_addr(&addr, &fty)
            }
            Expr::Index(..) => {
                let ety = if matches!(inferred, Ty::I64) { Ty::I64 } else { inferred.clone() };
                let addr = self.gen_lvalue_addr(e);
                self.load_from_addr(&addr, &ety)
            }
            Expr::Array(items) => {
                let elem_ty = match &ty {
                    Ty::Array(el, _) => (**el).clone(),
                    _ => items.first().map(|x| self.expr_ty(x)).unwrap_or(Ty::I64),
                };
                let esz = self.ty_size(&elem_ty).max(1);
                let n = items.len();
                let total = (esz * n).max(1);
                let off = self.alloc(total);
                self.zero_slot(off, total);
                for (i, it) in items.iter().enumerate() {
                    let v = self.gen_expr(it, Some(&elem_ty));
                    self.store_value_at(Reg::Rbp, disp_of(off) + (i * esz) as i32, &v, &elem_ty);
                }
                Slot { off, ty: Ty::Array(Box::new(elem_ty), n) }
            }
            Expr::StructLit(name, fields) => {
                let layout = self
                    .structs
                    .get(name)
                    .cloned()
                    .unwrap_or((Vec::new(), 8, 8));
                let (decl, size, _) = layout;
                let off = self.alloc(size.max(1));
                self.zero_slot(off, size.max(1));
                for (fname, fty, foff) in decl {
                    if let Some((_, val)) = fields.iter().find(|(n, _)| n == &fname) {
                        let v = self.gen_expr(val, Some(&fty));
                        self.store_value_at(Reg::Rbp, disp_of(off) + foff as i32, &v, &fty);
                    }
                }
                Slot { off, ty: Ty::Struct(name.clone()) }
            }
            Expr::Call(name, args)
                if (name == "len" || name == "cap") && args.len() == 1 =>
            {
                let aty = self.expr_ty(&args[0]);
                let res = self.alloc_slot(&Ty::Usize);
                match aty {
                    Ty::Array(_, n) if name == "len" => {
                        self.emit(Inst::MovImm(Reg::Rax, n as i64));
                        self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                    }
                    Ty::Slice(_) => {
                        let v = self.gen_expr(&args[0], None);
                        self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(v.off) + 8));
                        self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                    }
                    _ => {
                        self.emit(Inst::MovImm(Reg::Rax, 0));
                        self.emit(Inst::StoreGp(Reg::Rbp, disp_of(res.off), Reg::Rax));
                    }
                }
                res
            }
            Expr::Call(name, args) => self.gen_call(name, args),
        }
    }

    fn gen_call(&mut self, name: &str, args: &[Box<Expr>]) -> Slot {
        let sig = self.sigs.get(name).cloned();
        let param_tys: Vec<Ty> = match &sig {
            Some((p, _)) => p.clone(),
            None => args.iter().map(|a| self.expr_ty(a)).collect(),
        };
        let ret_opt: Option<Ty> = match &sig {
            Some((_, r)) => r.clone(),
            None => Some(Ty::I64),
        };
        let ret_ty = ret_opt.clone().unwrap_or(Ty::I64);
        let mut vals: Vec<(Slot, Ty)> = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let pt = param_tys
                .get(i)
                .cloned()
                .unwrap_or_else(|| self.expr_ty(a));
            let v = self.gen_expr(a, Some(&pt));
            vals.push((v, pt));
        }
        let eff_tys: Vec<Ty> = vals.iter().map(|(_, t)| t.clone()).collect();
        let (sret, locs) = self.classify_args(&eff_tys, &ret_opt);
        let ret_loc = self.classify_ret(&ret_opt);
        let res = self.alloc_slot(&ret_ty);

        // ---- stack arguments (System V overflow area) ----
        let mut stack_bytes = 0usize;
        for loc in &locs {
            if let ArgLoc::Stack { off, size } = loc {
                stack_bytes = stack_bytes.max(off + size);
            }
        }
        let stack_total = align_up(stack_bytes, 16);
        if stack_total > 0 {
            self.emit(Inst::SubRsp(stack_total as i32));
        }
        for ((v, pt), loc) in vals.iter().zip(locs.iter()) {
            if let ArgLoc::Stack { off, .. } = loc {
                let d = disp_of(v.off);
                if matches!(pt, Ty::Struct(_) | Ty::Array(..)) {
                    let sz = self.ty_size(pt);
                    self.copy_mem(Reg::Rsp, *off as i32, Reg::Rbp, d, sz);
                } else if matches!(pt, Ty::Slice(_)) {
                    self.emit(Inst::LoadGp(Reg::R11, Reg::Rbp, d));
                    self.emit(Inst::StoreGp(Reg::Rsp, *off as i32, Reg::R11));
                    self.emit(Inst::LoadGp(Reg::R11, Reg::Rbp, d + 8));
                    self.emit(Inst::StoreGp(Reg::Rsp, *off as i32 + 8, Reg::R11));
                } else {
                    self.emit(Inst::LoadGp(Reg::R11, Reg::Rbp, d));
                    self.emit(Inst::StoreGp(Reg::Rsp, *off as i32, Reg::R11));
                }
            }
        }
        // ---- register arguments ----
        for ((v, pt), loc) in vals.iter().zip(locs.iter()) {
            if let ArgLoc::Regs(chunks) = loc {
                let d = disp_of(v.off);
                let agg = matches!(pt, Ty::Struct(_) | Ty::Array(..) | Ty::Slice(_));
                for (ci, (idx, class)) in chunks.iter().enumerate() {
                    let chunk_off = (ci * 8) as i32;
                    match (class, agg, pt) {
                        (Class::Int, _, _) => {
                            self.emit(Inst::LoadGp(GP_ARG_REGS[*idx], Reg::Rbp, d + chunk_off));
                        }
                        (Class::Sse, false, Ty::F32) => {
                            self.emit(Inst::LoadF32(*idx as u8, Reg::Rbp, d));
                        }
                        (Class::Sse, false, _) => {
                            self.emit(Inst::LoadF64(*idx as u8, Reg::Rbp, d));
                        }
                        (Class::Sse, true, _) => {
                            self.emit(Inst::LoadGp(Reg::R11, Reg::Rbp, d + chunk_off));
                            self.emit(Inst::MovqXmmGp(*idx as u8, Reg::R11));
                        }
                    }
                }
            }
        }
        // ---- hidden return pointer for MEMORY-class aggregates ----
        if sret {
            self.emit(Inst::LeaLocal(Reg::Rdi, disp_of(res.off)));
        }
        self.emit(Inst::Call(name.to_string()));
        if stack_total > 0 {
            self.emit(Inst::AddRsp(stack_total as i32));
        }
        // ---- capture return value ----
        match &ret_loc {
            RetLoc::Mem(_) => { /* callee wrote directly into the res slot */ }
            RetLoc::Regs(chunks) => {
                let rd = disp_of(res.off);
                for (ci, (idx, class)) in chunks.iter().enumerate() {
                    let chunk_off = (ci * 8) as i32;
                    match class {
                        Class::Int => {
                            let reg = if *idx == 0 { Reg::Rax } else { Reg::Rdx };
                            self.emit(Inst::StoreGp(Reg::Rbp, rd + chunk_off, reg));
                        }
                        Class::Sse => {
                            self.emit(Inst::MovqGpXmm(Reg::R11, *idx as u8));
                            self.emit(Inst::StoreGp(Reg::Rbp, rd + chunk_off, Reg::R11));
                        }
                    }
                }
            }
        }
        res
    }

    fn compile_for(&mut self, v: &str, iter: &Expr, body: &[Stmt]) {
        let ity = self.expr_ty(iter);
        let (elem_ty, len_const, is_slice) = match &ity {
            Ty::Array(e, n) => ((**e).clone(), Some(*n), false),
            Ty::Slice(e) => ((**e).clone(), None, true),
            _ => (Ty::I64, Some(0), false),
        };
        let arr_slot = self.gen_expr(iter, Some(&ity));
        let esz = self.ty_size(&elem_ty).max(1);
        let voff = self.alloc(esz);
        self.zero_slot(voff, esz);
        self.vars.insert(v.to_string(), Slot { off: voff, ty: elem_ty.clone() });
        let idx_off = self.alloc(8);
        self.emit(Inst::MovImm(Reg::Rax, 0));
        self.emit(Inst::StoreGp(Reg::Rbp, disp_of(idx_off), Reg::Rax));
        let l_top = self.new_label();
        let l_end = self.new_label();
        self.emit(Inst::Label(l_top.clone()));
        self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(idx_off)));
        if is_slice {
            self.emit(Inst::LoadGp(Reg::R10, Reg::Rbp, disp_of(arr_slot.off) + 8));
        } else {
            self.emit(Inst::MovImm(Reg::R10, len_const.unwrap_or(0) as i64));
        }
        self.emit(Inst::CmpRR(Reg::Rax, Reg::R10));
        self.emit(Inst::Jcc(Cc::Jge, l_end.clone()));
        if is_slice {
            self.emit(Inst::LoadGp(Reg::R11, Reg::Rbp, disp_of(arr_slot.off)));
        } else {
            self.emit(Inst::LeaLocal(Reg::R11, disp_of(arr_slot.off)));
        }
        self.emit(Inst::LoadGp(Reg::R10, Reg::Rbp, disp_of(idx_off)));
        match esz {
            1 => self.emit(Inst::LeaIndex(Reg::Rax, Reg::R11, Reg::R10, 0, 0)),
            2 => self.emit(Inst::LeaIndex(Reg::Rax, Reg::R11, Reg::R10, 1, 0)),
            4 => self.emit(Inst::LeaIndex(Reg::Rax, Reg::R11, Reg::R10, 2, 0)),
            8 => self.emit(Inst::LeaIndex(Reg::Rax, Reg::R11, Reg::R10, 3, 0)),
            _ => {
                self.emit(Inst::MovImm(Reg::Rcx, esz as i64));
                self.emit(Inst::MulRR(Reg::R10, Reg::Rcx));
                self.emit(Inst::MovReg(Reg::Rax, Reg::R11));
                self.emit(Inst::AddRR(Reg::Rax, Reg::R10));
            }
        }
        let addr = self.alloc_slot(&Ty::Usize);
        self.emit(Inst::StoreGp(Reg::Rbp, disp_of(addr.off), Reg::Rax));
        let ev = self.load_from_addr(&addr, &elem_ty);
        self.copy_slot_to_off(&ev, voff, &elem_ty);
        for s in body {
            self.stmt(s);
        }
        self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(idx_off)));
        self.emit(Inst::MovImm(Reg::R10, 1));
        self.emit(Inst::AddRR(Reg::Rax, Reg::R10));
        self.emit(Inst::StoreGp(Reg::Rbp, disp_of(idx_off), Reg::Rax));
        self.emit(Inst::Jmp(l_top));
        self.emit(Inst::Label(l_end));
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let(n, ann, e) => {
                let ty = ann.clone().unwrap_or_else(|| self.expr_ty(e));
                let val = self.gen_expr(e, Some(&ty));
                let off = self.alloc(self.ty_size(&ty).max(1));
                self.copy_slot_to_off(&val, off, &ty);
                self.vars.insert(n.clone(), Slot { off, ty });
            }
            Stmt::Assign(lhs, rhs) => {
                let lty = self.expr_ty(lhs);
                let val = self.gen_expr(rhs, Some(&lty));
                if let Expr::Var(v) = lhs.as_ref() {
                    if let Some(var) = self.vars.get(v).cloned() {
                        self.copy_slot_to_off(&val, var.off, &lty);
                    }
                } else {
                    let addr = self.gen_lvalue_addr(lhs);
                    self.store_to_addr(&addr, &val, &lty);
                }
            }
            Stmt::Expr(e) => {
                let _ = self.gen_expr(e, None);
            }
            Stmt::If(cond, then, els) => {
                let cs = self.gen_expr(cond, None);
                self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(cs.off)));
                self.emit(Inst::TestRR(Reg::Rax));
                let l_else = self.new_label();
                let l_end = self.new_label();
                self.emit(Inst::Jcc(Cc::Je, l_else.clone()));
                for st in then {
                    self.stmt(st);
                }
                if let Some(e) = els {
                    self.emit(Inst::Jmp(l_end.clone()));
                    self.emit(Inst::Label(l_else));
                    for st in e {
                        self.stmt(st);
                    }
                    self.emit(Inst::Label(l_end));
                } else {
                    self.emit(Inst::Label(l_else));
                }
            }
            Stmt::While(cond, _invs, body) => {
                let l_top = self.new_label();
                let l_end = self.new_label();
                self.emit(Inst::Label(l_top.clone()));
                let cs = self.gen_expr(cond, None);
                self.emit(Inst::LoadGp(Reg::Rax, Reg::Rbp, disp_of(cs.off)));
                self.emit(Inst::TestRR(Reg::Rax));
                self.emit(Inst::Jcc(Cc::Je, l_end.clone()));
                for st in body {
                    self.stmt(st);
                }
                self.emit(Inst::Jmp(l_top));
                self.emit(Inst::Label(l_end));
            }
            Stmt::For(v, iter, _invs, body) => {
                self.compile_for(v, iter, body);
            }
            Stmt::Return(e) => {
                let rt = self.ret_ty.clone();
                self.gen_return_expr(e, rt.as_ref());
            }
        }
    }

    fn emit_return_value(&mut self, v: &Slot) {
        let d = disp_of(v.off);
        match self.ret_loc.clone() {
            RetLoc::Mem(size) => {
                let off = self.sret_off.unwrap_or(0);
                self.emit(Inst::LoadGp(Reg::R10, Reg::Rbp, disp_of(off)));
                self.copy_mem(Reg::R10, 0, Reg::Rbp, d, size);
                self.emit(Inst::MovReg(Reg::Rax, Reg::R10));
            }
            RetLoc::Regs(chunks) => {
                let agg = matches!(
                    self.ret_ty,
                    Some(Ty::Struct(_)) | Some(Ty::Array(..)) | Some(Ty::Slice(_))
                );
                for (ci, (idx, class)) in chunks.iter().enumerate() {
                    let chunk_off = (ci * 8) as i32;
                    match class {
                        Class::Int => {
                            let reg = if *idx == 0 { Reg::Rax } else { Reg::Rdx };
                            self.emit(Inst::LoadGp(reg, Reg::Rbp, d + chunk_off));
                        }
                        Class::Sse => {
                            let xmm = *idx as u8;
                            if !agg && self.ret_ty == Some(Ty::F32) {
                                self.emit(Inst::LoadF32(xmm, Reg::Rbp, d));
                            } else if !agg && self.ret_ty == Some(Ty::F64) {
                                self.emit(Inst::LoadF64(xmm, Reg::Rbp, d));
                            } else {
                                self.emit(Inst::LoadGp(Reg::R11, Reg::Rbp, d + chunk_off));
                                self.emit(Inst::MovqXmmGp(xmm, Reg::R11));
                            }
                        }
                    }
                }
            }
        }
    }

    /// Zero-initialised default return for a function that falls off the end.
    fn emit_default_return(&mut self) {
        match self.ret_loc.clone() {
            RetLoc::Mem(size) => {
                let off = self.sret_off.unwrap_or(0);
                self.emit(Inst::LoadGp(Reg::R10, Reg::Rbp, disp_of(off)));
                self.emit(Inst::MovImm(Reg::R11, 0));
                let mut k = 0usize;
                while k + 8 <= size {
                    self.emit(Inst::StoreGp(Reg::R10, k as i32, Reg::R11));
                    k += 8;
                }
                if size - k >= 4 {
                    self.emit(Inst::StoreU32(Reg::R10, k as i32, Reg::R11));
                    k += 4;
                }
                if size - k >= 2 {
                    self.emit(Inst::StoreU16(Reg::R10, k as i32, Reg::R11));
                    k += 2;
                }
                while k < size {
                    self.emit(Inst::StoreU8(Reg::R10, k as i32, Reg::R11));
                    k += 1;
                }
                self.emit(Inst::MovReg(Reg::Rax, Reg::R10));
            }
            RetLoc::Regs(chunks) => {
                self.emit(Inst::MovImm(Reg::Rax, 0));
                for (idx, class) in &chunks {
                    match class {
                        Class::Int => {
                            if *idx == 1 {
                                self.emit(Inst::MovImm(Reg::Rdx, 0));
                            }
                        }
                        Class::Sse => {
                            self.emit(Inst::MovImm(Reg::R11, 0));
                            self.emit(Inst::MovqXmmGp(*idx as u8, Reg::R11));
                        }
                    }
                }
            }
        }
    }

    fn gen_return_expr(&mut self, e: &Expr, want: Option<&Ty>) {
        let v = self.gen_expr(e, want);
        self.emit_return_value(&v);
        self.emit(Inst::Leave);
        self.emit(Inst::Ret);
    }

    pub fn compile(&mut self, f: &Fn) {
        self.insts.clear();
        self.vars.clear();
        self.frame_used = 0;
        self.fn_name = f.name.clone();
        self.ret_ty = f.ret.clone();
        self.ret_loc = self.classify_ret(&f.ret);
        let sret = matches!(self.ret_loc, RetLoc::Mem(_));
        self.sret_off = if sret { Some(self.alloc(8)) } else { None };
        let param_tys: Vec<Ty> = f.params.iter().map(|(_, t)| t.clone()).collect();
        let (_, locs) = self.classify_args(&param_tys, &f.ret);
        let mut pslots: Vec<(Slot, ArgLoc)> = Vec::new();
        for ((n, ty), loc) in f.params.iter().zip(locs.into_iter()) {
            let off = self.alloc(self.ty_size(ty).max(1));
            let s = Slot { off, ty: ty.clone() };
            self.vars.insert(n.clone(), s.clone());
            pslots.push((s, loc));
        }
        self.emit(Inst::PushRbp);
        self.emit(Inst::MovRbpRsp);
        self.subrsp_idx = self.insts.len();
        self.emit(Inst::SubRsp(0));
        if let Some(off) = self.sret_off {
            self.emit(Inst::StoreGp(Reg::Rbp, disp_of(off), Reg::Rdi));
        }
        for (s, loc) in &pslots {
            let d = disp_of(s.off);
            match loc {
                ArgLoc::Regs(chunks) => {
                    let agg = matches!(s.ty, Ty::Struct(_) | Ty::Array(..) | Ty::Slice(_));
                    for (ci, (idx, class)) in chunks.iter().enumerate() {
                        let chunk_off = (ci * 8) as i32;
                        match (class, agg, &s.ty) {
                            (Class::Int, _, _) => {
                                self.emit(Inst::StoreGp(Reg::Rbp, d + chunk_off, GP_ARG_REGS[*idx]));
                            }
                            (Class::Sse, false, Ty::F32) => {
                                self.emit(Inst::StoreF32(Reg::Rbp, d, *idx as u8));
                            }
                            (Class::Sse, false, _) => {
                                self.emit(Inst::StoreF64(Reg::Rbp, d, *idx as u8));
                            }
                            (Class::Sse, true, _) => {
                                self.emit(Inst::MovqGpXmm(Reg::R11, *idx as u8));
                                self.emit(Inst::StoreGp(Reg::Rbp, d + chunk_off, Reg::R11));
                            }
                        }
                    }
                }
                ArgLoc::Stack { off, .. } => {
                    let src = 16 + *off as i32;
                    if matches!(s.ty, Ty::Struct(_) | Ty::Array(..)) {
                        let sz = self.ty_size(&s.ty);
                        self.copy_mem(Reg::Rbp, d, Reg::Rbp, src, sz);
                    } else if matches!(s.ty, Ty::Slice(_)) {
                        self.emit(Inst::LoadGp(Reg::R11, Reg::Rbp, src));
                        self.emit(Inst::StoreGp(Reg::Rbp, d, Reg::R11));
                        self.emit(Inst::LoadGp(Reg::R11, Reg::Rbp, src + 8));
                        self.emit(Inst::StoreGp(Reg::Rbp, d + 8, Reg::R11));
                    } else {
                        self.emit(Inst::LoadGp(Reg::R11, Reg::Rbp, src));
                        self.emit(Inst::StoreGp(Reg::Rbp, d, Reg::R11));
                    }
                }
            }
        }
        let body = &f.body;
        let n = body.len();
        let mut implicit = false;
        for (i, st) in body.iter().enumerate() {
            if i + 1 == n {
                if let Stmt::Expr(e) = st {
                    let rt = self.ret_ty.clone();
                    self.gen_return_expr(e, rt.as_ref());
                    implicit = true;
                    continue;
                }
            }
            self.stmt(st);
        }
        if !implicit {
            self.emit_default_return();
            self.emit(Inst::Leave);
            self.emit(Inst::Ret);
        }
        let frame = align_up(self.frame_used, 16);
        self.insts[self.subrsp_idx] = Inst::SubRsp(frame as i32);
    }
}

pub fn compile_program(prog: &Program) -> Vec<FnGen> {
    let mut cg = CodeGen::new(prog);
    let mut fns = Vec::new();
    for f in &prog.fns {
        cg.compile(f);
        fns.push(FnGen { name: f.name.clone(), insts: std::mem::take(&mut cg.insts) });
    }
    fns
}
