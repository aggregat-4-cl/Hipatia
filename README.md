# hipatia — Hipatia Compiler & Theorem Prover (Aggregat 4 (Chile))

`hipatia` is a native, autonomous, ultra-light (< 2.5 MB) compiler, verifier and
theorem prover for the **Rattle** language (`.rt` files). It is written in pure
Rust (`std`/`core`) with **zero external crates** in `Cargo.toml` — no LLVM, no
Z3, no assembler subprocess: x86-64 machine code and ELF64 relocatable objects
are emitted directly from Rust.

**Version 1.0.0** — 100 % intellectual property of **Aggregat 4 (Chile)**,
licensed under Apache-2.0.

## Architecture

| Module | Role |
| --- | --- |
| `src/arena.rs` | Flat, contiguous, `u32`-indexed storage helper. |
| `src/ast.rs` | Typed AST: functions, structs, `extern "C"`, statements, expressions and the type system (`i8..i64`, `u8..u64`, `f32`, `f64`, `bool`, `usize`, `&T`, `&[T]`, `*const T`, `*mut T`, `[T; N]`, structs). |
| `src/lexer.rs` | Lexer for the `.rt` dialect (keywords, operators, integer/float literals with exponents, line/block comments). |
| `src/parser.rs` | Recursive-descent parser: `fn`, `let`, assignment, `if/else`, `while`/`for` with `invariant { … }`, `return`, structs, pointers/slices/arrays, `requires`/`ensures`, `extern "C"`. |
| `src/egraph.rs` | E-Graph engine: union-find, hash-consed e-classes/e-nodes, rewrite rules (commutativity, associativity, distributivity, cancellation, identities) with fired-rule accounting. |
| `src/poly_solver.rs` | Symbolic polynomials, canonical normal form, and Sturm sequences for strict sign decisions on univariate polynomials; emits normalized polynomial, degree and Sturm root count. |
| `src/interval.rs` | Affine interval arithmetic (tracks linear correlations such as `x - x = 0`). |
| `src/verifier.rs` | Fail-closed verifier: E-Graph + Poly-Solver/Sturm + Fourier-Motzkin linear solver + affine intervals; loop invariants (entry, preservation, exit); bounds, division-by-zero, pointer non-null, slice/pointer capacity (`offset + len <= cap`), FFI contracts, arity and declaration checks; emits structured proof steps. |
| `src/x86_emitter.rs` | Native x86-64 code generator and machine-code encoder (System V AMD64 ABI): integer and `f32`/`f64` XMM codegen, structs with aligned field offsets, pointers, slices, arrays, calls, stack frames, aggregate classification (INTEGER/SSE/MEMORY), stack arguments and hidden sret pointer. |
| `src/elf64_obj.rs` | Direct binary ELF64 relocatable-object writer in pure Rust: ELF64 header, `.text`, `.rela.text` (`R_X86_64_PLT32`), `.symtab`, `.strtab`, `.shstrtab`, `.note.GNU-stack`. |
| `src/main.rs` | CLI, proof-certificate writer and optional `-L/-l` link driver. |

## Language subset

- Functions: `fn f(a: i64, b: f64) -> f64 requires { … } ensures { … } { … }`; the last expression of a body is an implicit return.
- Types: `i8 i16 i32 i64 u8 u16 u32 u64 usize f32 f64 bool`, `*const T`, `*mut T`, `&T`, `&[T]`, `[T; N]`, user `struct` types.
- Structs: `struct S { field: T, … }`, struct literals `S { field: value, … }`, field and nested-field access/assignment, by-value passing/returning per System V ABI.
- Expressions: literals (integer, float with exponent, `true`/`false`), variables, `+ - * / %`, comparisons, `&&`/`||`, unary `- ! * &`, calls, indexing, fields, arrays, builtins `len(x)` and `cap(p)`.
- Statements: `let [x: T] = e;`, assignment through variables, fields, indices and pointers, `if/else`, `while` and `for v in iter` with optional `invariant { … }`, `return`, expression statements.
- FFI: `extern "C" { fn name(args…) -> ret; }`.

## Native code generation

- **System V AMD64 ABI**: integer/pointer arguments in `rdi, rsi, rdx, rcx, r8, r9`; floating-point arguments in `xmm0..xmm7`; return values in `rax` (integer/pointer), `xmm0` (`f32`/`f64`) or the ABI aggregate registers.
- **Aggregates**: structs and arrays are laid out with natural alignment; aggregates of up to 16 bytes are classified per eightbyte as INTEGER or SSE, larger aggregates are MEMORY class. Overflow arguments are placed on the stack in order; MEMORY-class returns use the hidden sret pointer in `rdi`. Verified in both directions against `gcc`/C (see `tests/abi.rt`).
- **Real machine code**: `mov`, `movsd/movss`, `movq`, `addss/addsd`, `subss/subsd`, `mulss/mulsd`, `divss/divsd`, `ucomiss/ucomisd`, `cvtss2sd/cvtsd2ss`, `cvtsi2sd`, `setcc`, `jcc`, `jmp`, `call` (PLT32), `ret`, `imul`, `idiv`, stack-frame prologue/epilogue.
- **Native `f32`/`f64`**: values live in stack slots; conversions between `f32` and `f64` are inserted where numeric contexts mix them; integer literals/variables are converted to float when required.
- **Direct ELF64**: objects are written by `src/elf64_obj.rs` without calling `gcc -c` or any assembler.

## Verification (fail-closed)

A program is compiled only if every obligation is proved:

- **Theorem proving**: `ensures` under `requires` is proved by E-Graph equivalence (with fired rule counts), polynomial/Sturm sign decisions (with Sturm root count), Fourier-Motzkin elimination and affine intervals.
- **Loop invariants**: explicit `invariant { … }` clauses are checked on entry, preserved inductively by the loop body (variables modified by the body are havoced), and assumed together with the negated loop condition after the loop.
- **Memory safety**: array/slice indices are proven in bounds before access; pointer dereference requires a proof of `p != 0`; slice access requires non-null plus `i < len(s)`; division/remainder requires a provably nonzero divisor.
- **FFI boundary**: pointer and slice arguments must be provably non-null; when an array pointer with an offset is passed together with a length argument, `offset + len <= cap` is proved before the call.
- **Well-formedness**: undeclared variables, unknown functions and argument-count mismatches are rejected.
- **Proof certificates**: `--emit-proof` prints a structured certificate (and writes it next to the output as `<name>.proof`) containing E-Graph rules fired, normalized polynomials and Sturm roots, Fourier-Motzkin facts, affine interval ranges, invariant entry/preservation/exit steps, pointer/capacity obligations and a final `status: VERIFIED (fail-closed)`.

## CLI

```
hipatia <input.rt> -o <output> [-L <dir> -l <lib>] [--verify-only] [--emit-proof] [--dump-ir] [--version]
```

- Without `-L/-l`, `-o` receives a relocatable ELF64 object (`.o`) ready for `gcc`.
- With both `-L <dir> -l <lib>`, `hipatia` writes a temporary object, invokes `gcc` to link it into the final executable, and removes the temporary object.
- `--verify-only` stops after verification (combine with `--emit-proof` for a certificate without code generation).

Credits: **Hipatia Compiler & Theorem Prover — Aggregat 4 (Chile)**.

## Build & install

```
cargo build --release
cp target/release/hipatia ~/.local/bin/hipatia
```

Release profile: `opt-level = 3`, `lto = true`, `strip = "symbols"`,
`panic = "abort"`. The stripped binary is about **771 KiB** (well under the
2.5 MB budget) and has zero crate dependencies.

## Tests

Run the full battery with `tests/run_tests.sh` (74 checks, exit code 0 iff all
pass). It requires `gcc`, `objdump`, `file`, the Hölle math kernel archive at
`~/kvasir-engine/holle-math-kernel/target/release/libholle_math_kernel.a`, and
optionally `~/.local/bin/rattle-elf2exe`.

| Test | What it validates |
| --- | --- |
| `prueba1.rt` | Nonlinear theorem (`x*x - 2*x + 2 > 0`) by Poly-Solver/Sturm and algebraic equivalence by E-Graph; `--emit-proof` certificate and `.proof` file; `--verify-only`. |
| `bad_access.rt`, `bad_div.rt` | Fail-closed bounds and division-by-zero rejection. |
| `bad_ptr.rt`, `bad_cap.rt`, `bad_inv.rt` | Fail-closed null dereference, capacity (`i < cap(p)`), and loop-invariant preservation rejection. |
| `ffi_bad_cap.rt`, `ffi_bad_null.rt` | Fail-closed FFI capacity (`off + len <= 4`) and null-pointer rejection. |
| `bad_call.rt`, `bad_var.rt` | Fail-closed arity mismatch and undeclared-variable rejection. |
| `t3.rt` + `driver3.c` | Native ELF64 object, C linking, execution (`5`), and PE32+ conversion with `rattle-elf2exe`. |
| `t4.rt` + `driver4.c` | FFI link against `libholle_math_kernel.a` (`holle_liquid_cache_version` → `1`). |
| `floats.rt` + `driver_floats.c` | `f32`/`f64` XMM arguments/returns, mixed conversions, comparisons; `objdump` confirms `addss`, `mulsd`, `ucomisd`, `cvtss2sd`. |
| `structs.rt` + `driver_structs.c` | Struct layout/fields, pointer writes (`*mut i64`), slices to FFI, mixed struct pointer fields. |
| `ffi.rt` + `driver_ffi.c` | `HolleCpuCaps` and `HolleModelSpec` structs via pointers to the Hölle kernel, plus an `f32` slice argument. |
| `loops.rt` + `driver_loops.c` | `while`/`for`, invariants, array and pointer indexing; certificate includes invariant entry/preservation/exit, pointer and capacity steps. |
| `ffi_ok.rt` + `driver_cap.c` | `offset + len <= cap` obligation proved before an FFI call with `&a[off]`. |
| `abi.rt` + `driver_abi.c` | System V aggregate classes (INTEGER/SSE/MEMORY), structs/arrays by value in both directions, hidden sret pointer, stack arguments, 8 GP / 9 XMM overflow, slice return in `rax`/`rdx`, 17 mixed args. |
| `core.rt` + `driver_core.c` | Recursion, `i64→f64` conversion, `f32` comparisons, negative literals, `for` over slices, arrays of structs, nested loops. |
| `mainlink.rt` | Direct `-L/-l` linking mode and temporary-object cleanup. |

## Property

100 % property of **Aggregat 4 (Chile)**. License Apache-2.0.
