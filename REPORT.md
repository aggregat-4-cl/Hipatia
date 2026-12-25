# Informe técnico — hipatia 1.0.0

**Propiedad intelectual:** 100 % Aggregat 4 (Chile). Licencia Apache-2.0.

## 1. Resumen

`hipatia` es un compilador, verificador y demostrador de teoremas autónomo
para el lenguaje Rattle (`.rt`), escrito íntegramente en Rust puro
(`std`/`core`), sin crates externos, sin LLVM y sin Z3. Verifica contratos de
forma *fail-closed*, demuestra teoremas con E-Graph + solver polinómico/Sturm +
Fourier-Motzkin + intervalos afines, y emite código máquina x86-64 real dentro
de objetos ELF64 válidos directamente desde Rust (sin `gcc -c` ni ensamblador
externo).

La versión **1.0.0** añade generación de código nativa para `f32`/`f64` en
registros XMM, structs con offsets alineados, punteros, slices, arrays,
clasificación de agregados según el ABI System V AMD64 (incluyendo argumentos
en pila y retorno por puntero oculto `sret`), verificación de invariantes de
bucle, obligaciones de no-nulidad de punteros y de capacidad
(`offset + len <= cap`) antes de lecturas y llamadas FFI, y certificados de
prueba estructurados (`--emit-proof` → `.proof`).

## 2. Arquitectura

| Módulo | Responsabilidad |
| --- | --- |
| `src/lexer.rs`, `src/parser.rs`, `src/ast.rs` | Front-end del dialecto `.rt`: `fn`, `let`, asignación, `if/else`, `while`/`for` con `invariant { … }`, `return`, `struct`, punteros `*const T`/`*mut T`, referencias `&T`, slices `&[T]`, arrays `[T; N]`, literales enteros/flotantes, `extern "C"`, contratos `requires`/`ensures`. |
| `src/arena.rs` | Almacenamiento plano contiguo indexado por `u32`. |
| `src/egraph.rs` | E-Graph con Union-Find, e-classes/e-nodes con hash-consing y reglas de reescritura (conmutatividad, asociatividad, distributividad, cancelación, identidades); contabiliza reglas disparadas (`fired`). |
| `src/poly_solver.rs` | Polinomios simbólicos multivariados, forma canónica y sucesiones de Sturm para decidir positividad/negatividad estricta univariada; expone polinomio normalizado, grado y número de raíces de Sturm. |
| `src/interval.rs` | Aritmética de intervalos afines. |
| `src/verifier.rs` | Verificación fail-closed: E-Graph + Poly-Solver/Sturm + eliminación de Fourier-Motzkin + intervalos afines; invariantes de bucle (entrada, preservación, salida); cotas de índices, división por cero, no-nulidad de punteros, capacidad de slices/punteros, contratos FFI (`offset + len <= cap`), aridad y variables/funciones declaradas; emite pasos de prueba estructurados. |
| `src/x86_emitter.rs` | Generador de código x86-64 nativo y codificador de instrucciones (ABI System V AMD64): enteros, `f32`/`f64` en XMM, structs/arrays/slices, punteros, llamadas, frames de pila alineados a 16 bytes, clasificación de agregados INTEGER/SSE/MEMORY, argumentos en pila y puntero oculto `sret`. |
| `src/elf64_obj.rs` | Escritor binario ELF64 relocalizable directo en Rust: cabecera ELF64, `.text`, `.rela.text` (`R_X86_64_PLT32`), `.symtab`, `.strtab`, `.shstrtab`, `.note.GNU-stack`. |
| `src/main.rs` | CLI, emisión del certificado `.proof` y modo de enlazado directo `-L/-l`. |

## 3. Verificador endurecido

- **Invariantes explícitos e inferidos:** cada `invariant { … }` se prueba en la
  entrada del bucle; las variables modificadas por el cuerpo se *havocan*
  simbólicamente y se comprueba la preservación del invariante; tras el bucle se
  asume el invariante junto con la negación de la condición de salida. Se
  registran pasos `[Invariant/Entry]`, `[Invariant/Inferred]`,
  `[Invariant/Preservation]` y `[Invariant/Exit]`; las condiciones de bucle se
  resumen con rangos de intervalos afines.
- **Punteros no nulos:** todo `*p` exige demostrar `p != 0`; los argumentos
  puntero/slice de llamadas `extern "C"` exigen la misma prueba en la frontera
  FFI (`[Pointer/Logic]`, `[Pointer/FFI]`).
- **Capacidad:** el acceso `p[i]` sobre punteros requiere `i < cap(p)`; sobre
  slices requiere `p != 0`, `i >= 0` e `i < len(s)`; en llamadas FFI con
  `&base[offset]` y un argumento de longitud (`len`, `n`, `count`, `size`,
  `bytes`) se prueba `offset + len <= cap(base)` (o `<= N` si `base` es un array
  de longitud `N`) antes de la llamada (`[FFI Capacity]`).
- **Otras obligaciones:** índices de array en `[0, N)`, divisor demostrablemente
  distinto de cero, variables declaradas, funciones conocidas y aridad exacta.
- **Certificado `--emit-proof`:** se imprime y se escribe como `<salida>.proof`
  (o `<entrada>.proof` con `--verify-only`) con crédito, versión, lógica,
  contratos, pasos estructurados y estado final `VERIFIED (fail-closed)`. Los
  pasos incluyen reglas E-Graph disparadas, polinomio normalizado/grado/raíces
  de Sturm, hechos de Fourier-Motzkin y rangos de intervalos afines.

## 4. Generación de código nativa y ABI System V AMD64

- **Registros:** argumentos enteros/punteros en `rdi, rsi, rdx, rcx, r8, r9`;
  argumentos `f32`/`f64` en `xmm0..xmm7`; retorno en `rax`, `xmm0` o registros
  de agregado. Los contadores GP y XMM son independientes.
- **Agregados:** structs y arrays con offsets alineados naturalmente. Los
  agregados de hasta 16 bytes se clasifican por octeto (INTEGER/SSE, con regla
  de fusión INTEGER preferente); los mayores de 16 bytes son MEMORY. Los
  argumentos que agotan registros van a la pila en orden; los retornos MEMORY
  usan el puntero oculto en `rdi` (`sret`) y lo devuelven en `rax`.
- **Instrucciones reales:** `mov`, `movsd`/`movss`, `movq` (GP↔XMM),
  `addss`/`addsd`, `subss`/`subsd`, `mulss`/`mulsd`, `divss`/`divsd`,
  `ucomiss`/`ucomisd`, `cvtss2sd`/`cvtsd2ss`, `cvtsi2sd`, `setcc`, `jcc`,
  `jmp`, `call` (PLT32), `imul`, `idiv`, `leave`, `ret`, prólogo/epílogo.
- **Locales y expresiones:** cada variable y temporal ocupa un slot en el frame
  (`rbp - offset`); las copias de agregados son exactas (qword + cola 4/2/1
  bytes) para no pisar padding ni campos vecinos. El frame se parchea al final
  alineado a 16 bytes.
- **Verificación cruzada con C:** `tests/abi.rt` + `tests/driver_abi.c`
  ejercitan las clases INTEGER, SSE y MEMORY en ambos sentidos, structs de 8,
  12, 16 y 24 bytes, structs mixtos y con arrays internos, 8 argumentos enteros,
  9 `f64`, 17 argumentos mixtos con desbordamiento a pila, retorno de slice en
  `rax`/`rdx`, y `sret` combinado con parámetros en pila.

## 5. Tamaño y compilación

- Perfil release: `opt-level = 3`, `lto = true`, `strip = "symbols"`,
  `panic = "abort"`.
- Binario instalado en `~/.local/bin/hipatia`: **789 168 bytes** (~771 KiB),
  PIE ELF64 x86-64 `stripped`, < 32 % del presupuesto de 2,5 MB.
- `cargo build --release` sin warnings; `cargo test --release` correcto.
- Toolchain: `rustc 1.101.0` / `cargo 1.101.0`. Sin dependencias de crates.

## 6. Resultados de validación

Batería completa: `tests/run_tests.sh` → **74 comprobaciones, 0 fallos**
(`SUMMARY: 74 passed, 0 failed`), tiempo total ~0,79 s.

| Prueba | Resultado |
| --- | --- |
| 1. `prueba1.rt` (teorema no lineal + equivalencia) | `pos2` demostrado por Poly-Solver/Sturm (`x*x - 2*x + 2 > 0`, grado 2, 0 raíces Sturm); `equiv` por E-Graph (`add_comm`, `mul_comm`, `mul_dist_add`, `mul_dist_sub`); `p1.proof` escrito con `status: VERIFIED (fail-closed)`; `--verify-only` no genera `.o`. ~4 ms. |
| 2. Rechazos fail-closed (9 casos) | `bad_access.rt` (`Bounds failed`), `bad_div.rt` (división por cero), `bad_ptr.rt` (`deref`), `bad_cap.rt` (`Capacity failed`), `bad_inv.rt` (invariante no preservado), `ffi_bad_cap.rt` (`FFI Capacity failed`), `ffi_bad_null.rt` (`FFI`), `bad_call.rt` (aridad), `bad_var.rt` (variable no declarada): todos `exit=1`. |
| 3. `t3.rt` + `driver3.c` + `rattle-elf2exe` | `t3.o` ELF64 relocalizable x86-64; enlaza con `gcc`; imprime `5`; `t3.exe` PE32+ consola x86-64, 6 secciones (53 248 bytes desde ELF de 15 920 bytes). |
| 4. `t4.rt` + `libholle_math_kernel.a` | Enlaza y ejecuta: `holle_liquid_cache_version()` → `1`; relocalización `R_X86_64_PLT32` correcta. |
| 5. `floats.rt` + `driver_floats.c` | Salida `3.75 3.00 9.50 4.00 -3.25 1 1.50`; `objdump` confirma `addss`, `mulsd`, `ucomisd`, `cvtss2sd`. |
| 6. `structs.rt` + `driver_structs.c` | Salida `107.00 42 42 27 1005`: layouts de struct, escritura vía `*mut i64`, slice `&[f32]` a C, campo `Mixed` (tag u8 + value u64 + tail u32). |
| 7. `ffi.rt` + `driver_ffi.c` | Salida `cache_line=64 weights=284 slice=7.00`: `HolleCpuCaps` (32 bytes) y `HolleModelSpec` (44 bytes) pasados por puntero al kernel Hölle; slice `f32` a C. |
| 8. `loops.rt` + `driver_loops.c` | Salida `45 100 10 18`; certificado con `[Invariant/Entry]`, `[Invariant/Preservation]`, `[Invariant/Exit]`, `[Pointer/Logic]`, `[Capacity]`, `Fourier-Motzkin`, `Affine-Interval`; `loops.proof` contiene la preservación del invariante. ~4 ms. |
| 9. `ffi_ok.rt` + `driver_cap.c` | Obligación `offset + len <= cap` demostrada antes de `sum_ptr(&a[off], len)`; salida `5`. |
| 10. `abi.rt` + `driver_abi.c` | Salidas: `sum8=108 sum9f=126.0 mix=55.0`; clases por valor; `calls: 204 285.0 13 140 9.5 11.8 3700 7.5 2333 123 321.0 3.8 7.2 67 5.5 310 321 6.0`; `pass_slice: p_ok=1 n=3 sum=24`; `many_mixed=153.0 c_many=153.0`; `sret_mixed=1.5,3.0,23.0`. ~5 ms. |
| 11. `core.rt` + `driver_core.c` | `fact=720 cvt=3.50 cmp(1,2)=35 cmp(2,2)=26 cmp(3,2)=44 neg=-1.50` y `for_slice=15 choose=1.25,-2.50 vec=11.50 nested=16 add3=6 abs=3.50,2.50`. |
| 12. `mainlink.rt` | Enlazado directo con `-L … -l holle_math_kernel`; ejecuta con código 0; objeto temporal `.hip.o` eliminado. |
| 13. CLI | `--version` → `version 1.0.0`, crédito `Aggregat 4 (Chile)`. |

## 7. Estado de preparación para `~/kvasir-engine/rattle-runtime/`

- **Portador nativo y FFI:** cubierto. `hipatia` emite objetos ELF64 enlazables
  contra `libholle_math_kernel.a`, con ABI System V completo para enteros,
  flotantes, structs, punteros, slices y arrays, y modo de enlace directo.
- **Contratos y verificación:** `requires`/`ensures`, invariantes de bucle,
  cotas de arrays/slices, capacidad de punteros, no-nulidad, división por cero,
  contratos de capacidad en FFI y certificados de prueba estructurados.
- **Brecha de sintaxis:** los `.rt` de `rattle-runtime/src/*.rt` usan
  construcciones del dialecto Rattle/AnTT completo (`#![targets(...)]`,
  `ghost`, predicados AnTT de `specs/Lib.antt`, módulos/re-exports) que el
  front-end actual todavía no parsea; requieren una capa de adaptación o
  extensión del parser para verificación directa de esos módulos. La lógica C
  del runtime ya es utilizable vía FFI.
- **Límites conocidos del subconjunto:** no hay asignación dinámica de memoria,
  cadenas ni funciones variádicas; toda función `extern "C"` debe declararse
  con prototipo fijo.

## 8. Integridad de la carpeta de subida

`~/hipatia-github-upload/` contiene únicamente `Cargo.toml`, `src/`, `tests/`,
`README.md`, `REPORT.md`, `LICENSE`, `CITATION.cff` y `.gitignore` — sin
`target/`, `Cargo.lock`, objetos `.o`/`.exe`, binarios ni archivos temporales.

## 9. Créditos

Hipatia Compiler & Theorem Prover — **Aggregat 4 (Chile)**.
