// ELF64 Relocatable object writer — direct binary emission in pure Rust.
// No external crates, no assembler subprocess.
// Sections: .text, .rela.text, .symtab, .strtab, .shstrtab, .note.GNU-stack.

use crate::x86_emitter::{inst_size, FnGen, Inst};
use std::collections::HashMap;

fn cstr(s: &str) -> Vec<u8> {
    let mut v = s.as_bytes().to_vec();
    v.push(0);
    v
}

struct W {
    buf: Vec<u8>,
}

impl W {
    fn new() -> Self {
        W { buf: Vec::new() }
    }
    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.buf.extend_from_slice(b);
    }
}

fn shdr(name: u32, typ: u32, flags: u64, offset: u64, size: u64,
        link: u32, info: u32, align: u64, entsize: u64) -> Vec<u8> {
    let mut w = W::new();
    w.u32(name);
    w.u32(typ);
    w.u64(flags);
    w.u64(0);      // sh_addr
    w.u64(offset);
    w.u64(size);
    w.u32(link);
    w.u32(info);
    w.u64(align);
    w.u64(entsize);
    debug_assert_eq!(w.buf.len(), 64);
    w.buf
}

fn sym(name: u32, info: u8, shndx: u16, value: u64, size: u64) -> Vec<u8> {
    let mut w = W::new();
    w.u32(name);
    w.u8(info);
    w.u8(0);       // st_other
    w.u16(shndx);
    w.u64(value);
    w.u64(size);
    debug_assert_eq!(w.buf.len(), 24);
    w.buf
}

fn rela(offset: u64, sym_idx: usize, rtype: u64, addend: i64) -> Vec<u8> {
    let mut w = W::new();
    w.u64(offset);
    w.u64(((sym_idx as u64) << 32) | rtype); // Elf64_Rela.r_info
    w.i64(addend);
    debug_assert_eq!(w.buf.len(), 24);
    w.buf
}

pub fn write_object(fns: &[FnGen], extern_names: &[String], path: &str) -> Result<(), String> {
    const R_X86_64_PLT32: u64 = 4;
    const TEXT_IDX: u32 = 1;
    const SYMTAB_IDX: u32 = 3;
    const STRTAB_IDX: u32 = 4;
    const SHSTRTAB_IDX: u32 = 5;

    // ---- pass 1: label addresses (function symbols + internal labels) ----
    let mut label_addr: HashMap<String, usize> = HashMap::new();
    let mut fn_offsets: Vec<usize> = Vec::new();
    let mut off = 0usize;
    for f in fns {
        fn_offsets.push(off);
        label_addr.insert(f.name.clone(), off);
        let sizes: Vec<usize> = f.insts.iter().map(inst_size).collect();
        let mut local = 0usize;
        for (i, inst) in f.insts.iter().enumerate() {
            if let Inst::Label(l) = inst {
                label_addr.insert(l.clone(), off + local);
            }
            local += sizes[i];
        }
        off += local;
    }

    // ---- pass 2: encode bytes and collect external relocations ----
    let mut text: Vec<u8> = Vec::new();
    let mut relocs: Vec<(usize, String)> = Vec::new(); // (rel32 field offset, symbol)
    for f in fns {
        let mut cur = text.len();
        for inst in &f.insts {
            match inst {
                Inst::Call(t) => {
                    if !label_addr.contains_key(t) {
                        relocs.push((cur + 1, t.clone()));
                    }
                }
                _ => {}
            }
            inst.encode(&mut text, &label_addr);
            cur = text.len();
        }
    }

    // ---- symbol table contents ----
    let mut sym_names: Vec<String> = Vec::new();
    for f in fns {
        sym_names.push(f.name.clone());
    }
    for e in extern_names {
        sym_names.push(e.clone());
    }
    let sym_index_of = |name: &str| -> Option<usize> {
        sym_names.iter().position(|n| n == name)
    };

    // ---- section layout ----
    let ehsize = 64usize;
    let text_off = ehsize;
    let text_size = text.len();
    let rela_size = relocs.len() * 24;
    let rela_off = text_off + text_size;
    let symtab_size = (sym_names.len() + 1) * 24;
    let symtab_off = rela_off + rela_size;

    let mut strtab: Vec<u8> = vec![0];
    let mut sym_name_offsets: Vec<u32> = vec![0];
    for n in &sym_names {
        sym_name_offsets.push(strtab.len() as u32);
        strtab.extend_from_slice(&cstr(n));
    }
    let strtab_off = symtab_off + symtab_size;

    let shstrtab_names = ["", ".text", ".rela.text", ".symtab", ".strtab", ".shstrtab", ".note.GNU-stack"];
    let mut shstrtab: Vec<u8> = Vec::new();
    let mut sh_name_offsets: Vec<u32> = Vec::new();
    for n in shstrtab_names.iter() {
        sh_name_offsets.push(shstrtab.len() as u32);
        shstrtab.extend_from_slice(&cstr(n));
    }
    let shstrtab_off = strtab_off + strtab.len();
    let shoff = shstrtab_off + shstrtab.len();
    let shnum = 7usize;

    // ---- write bytes ----
    let mut out: Vec<u8> = Vec::new();
    {
        let mut w = W::new();
        let ident: [u8; 16] = [0x7f, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        w.bytes(&ident);
        w.u16(1);             // ET_REL
        w.u16(0x3e);          // EM_X86_64
        w.u32(1);             // EV_CURRENT
        w.u64(0);             // e_entry
        w.u64(0);             // e_phoff
        w.u64(shoff as u64);
        w.u32(0);             // e_flags
        w.u16(64);            // e_ehsize
        w.u16(0);             // e_phentsize
        w.u16(0);             // e_phnum
        w.u16(64);            // e_shentsize
        w.u16(shnum as u16);
        w.u16(SHSTRTAB_IDX as u16);
        out.extend_from_slice(&w.buf);
    }
    debug_assert_eq!(out.len(), text_off);
    out.extend_from_slice(&text);
    // .rela.text
    {
        let mut w = W::new();
        for (roff, name) in &relocs {
            let idx = sym_index_of(name).ok_or_else(|| format!("undefined symbol {}", name))?;
            w.bytes(&rela(*roff as u64, idx + 1, R_X86_64_PLT32, -4));
        }
        out.extend_from_slice(&w.buf);
    }
    debug_assert_eq!(out.len(), symtab_off);
    // .symtab
    {
        let mut w = W::new();
        w.bytes(&sym(0, 0, 0, 0, 0)); // null symbol
        for (i, f) in fns.iter().enumerate() {
            let code_len: usize = f.insts.iter().map(inst_size).sum();
            w.bytes(&sym(sym_name_offsets[i + 1], 0x12, TEXT_IDX as u16,
                         fn_offsets[i] as u64, code_len as u64)); // GLOBAL|FUNC, value = offset in .text
        }
        for j in 0..extern_names.len() {
            w.bytes(&sym(sym_name_offsets[1 + fns.len() + j], 0x11, 0,
                         0, 0)); // GLOBAL|OBJECT, undefined
        }
        out.extend_from_slice(&w.buf);
    }
    debug_assert_eq!(out.len(), strtab_off);
    out.extend_from_slice(&strtab);
    debug_assert_eq!(out.len(), shstrtab_off);
    out.extend_from_slice(&shstrtab);
    debug_assert_eq!(out.len(), shoff);
    // section headers
    out.extend_from_slice(&vec![0u8; 64]); // null
    out.extend_from_slice(&shdr(sh_name_offsets[1], 1, 0x6, text_off as u64,
                                text_size as u64, 0, 0, 1, 0)); // .text PROGBITS ALLOC|EXECINSTR
    out.extend_from_slice(&shdr(sh_name_offsets[2], 4, 0, rela_off as u64,
                                rela_size as u64, SYMTAB_IDX, TEXT_IDX, 8, 24)); // .rela.text
    out.extend_from_slice(&shdr(sh_name_offsets[3], 2, 0, symtab_off as u64,
                                symtab_size as u64, STRTAB_IDX, 1, 8, 24)); // .symtab
    out.extend_from_slice(&shdr(sh_name_offsets[4], 3, 0, strtab_off as u64,
                                strtab.len() as u64, 0, 0, 1, 0)); // .strtab
    out.extend_from_slice(&shdr(sh_name_offsets[5], 3, 0, shstrtab_off as u64,
                                shstrtab.len() as u64, 0, 0, 1, 0)); // .shstrtab
    out.extend_from_slice(&shdr(sh_name_offsets[6], 1, 0, 0,
                                0, 0, 0, 1, 0)); // .note.GNU-stack
    debug_assert_eq!(out.len(), shoff + shnum * 64);
    std::fs::write(path, out).map_err(|e| format!("write {}: {}", path, e))
}
