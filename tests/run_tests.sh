#!/bin/bash
# Official validation battery for hipatia 1.0.0 — Aggregat 4 (Chile).
set -u

HIP="${HIPATIA:-$HOME/.local/bin/hipatia}"
T=$(cd "$(dirname "$0")" && pwd)
W="${HIPATIA_WORK:-/tmp/hipatia_tests}"
K="$HOME/kvasir-engine/holle-math-kernel/target/release"

rm -rf "$W"
mkdir -p "$W"

PASS=0
FAIL=0

pass() { PASS=$((PASS + 1)); echo "  [PASS] $1"; }
fail() { FAIL=$((FAIL + 1)); echo "  [FAIL] $1"; }

check_eq() { # desc actual expected
    if [ "$2" = "$3" ]; then pass "$1"; else fail "$1 (got '$2', expected '$3')"; fi
}

check_has() { # desc haystack needle
    case "$2" in
        *"$3"*) pass "$1" ;;
        *) fail "$1 (missing '$3')" ;;
    esac
}

run_ok() { # desc cmd...
    local d="$1"; shift
    if "$@" >"$W/last_out.txt" 2>&1; then
        pass "$d"
    else
        fail "$d ($(head -c 300 "$W/last_out.txt"))"
    fi
}

fail_reason() { # desc expected-substring cmd...
    local d="$1" pat="$2"; shift 2
    local out rc
    out=$("$@" 2>&1)
    rc=$?
    if [ "$rc" -ne 0 ] && printf '%s' "$out" | grep -qF -- "$pat"; then
        pass "$d (exit=$rc)"
    else
        fail "$d (exit=$rc, expected rejection containing '$pat'; got: $(printf '%s' "$out" | head -c 240))"
    fi
}

line() { printf '%s\n' "$1" | sed -n "$2p"; }

echo "=== 1. Proof certificates: E-Graph + Sturm + Affine intervals ==="
out=$("$HIP" "$T/prueba1.rt" -o "$W/p1.o" --emit-proof 2>&1)
rc=$?
check_eq "prueba1.rt verifies (exit 0)" "$rc" "0"
check_has "nonlinear theorem proved by Poly-Solver/Sturm" "$out" "[Poly-Solver/Sturm]"
check_has "Sturm root count reported" "$out" "Sturm root count"
check_has "algebraic equivalence proved by E-Graph" "$out" "[E-Graph] rules:"
check_has "E-Graph fired rule accounting" "$out" "add_comm"
check_has "affine interval analysis reported" "$out" "[Affine-Interval]"
if [ -s "$W/p1.proof" ] && grep -qF "status: VERIFIED (fail-closed)" "$W/p1.proof"; then
    pass "proof certificate file p1.proof written next to output"
else
    fail "proof certificate file p1.proof written next to output"
fi
cp "$T/prueba1.rt" "$W/vo.rt"
run_ok "--verify-only succeeds" "$HIP" "$W/vo.rt" --verify-only --emit-proof
if [ -s "$W/vo.proof" ] && [ ! -e "$W/vo.o" ]; then
    pass "--verify-only writes proof file but no object file"
else
    fail "--verify-only writes proof file but no object file"
fi

echo "=== 2. Fail-closed rejection battery ==="
fail_reason "bad_access.rt: out-of-bounds index" "Bounds failed" \
    "$HIP" "$T/bad_access.rt" -o "$W/x.o"
fail_reason "bad_div.rt: possible division by zero" "possible division by zero" \
    "$HIP" "$T/bad_div.rt" -o "$W/x.o"
fail_reason "bad_ptr.rt: null pointer dereference" "pointer validity failed (deref)" \
    "$HIP" "$T/bad_ptr.rt" -o "$W/x.o"
fail_reason "bad_cap.rt: missing capacity bound" "Capacity failed" \
    "$HIP" "$T/bad_cap.rt" -o "$W/x.o"
fail_reason "bad_inv.rt: loop invariant not preserved" "loop invariant not preserved" \
    "$HIP" "$T/bad_inv.rt" -o "$W/x.o"
fail_reason "ffi_bad_cap.rt: FFI offset + len <= cap" "FFI Capacity failed" \
    "$HIP" "$T/ffi_bad_cap.rt" -o "$W/x.o"
fail_reason "ffi_bad_null.rt: FFI pointer non-null" "pointer validity failed (FFI)" \
    "$HIP" "$T/ffi_bad_null.rt" -o "$W/x.o"
fail_reason "bad_call.rt: arity mismatch" "argument(s)" \
    "$HIP" "$T/bad_call.rt" -o "$W/x.o"
fail_reason "bad_var.rt: undeclared variable" "undeclared variable" \
    "$HIP" "$T/bad_var.rt" -o "$W/x.o"

echo "=== 3. Native x86-64 ELF64 codegen, linking, PE32+ conversion ==="
run_ok "t3.rt compiles to ELF64 object" "$HIP" "$T/t3.rt" -o "$W/t3.o"
check_has "t3.o is a relocatable x86-64 ELF64 object" "$(file -b "$W/t3.o")" "ELF 64-bit LSB relocatable, x86-64"
run_ok "link t3.o with C driver (gcc)" gcc -o "$W/t3" "$W/t3.o" "$T/driver3.c"
t3_out=$("$W/t3")
check_eq "t3 runs: add(2,3)=5" "$t3_out" "5"
if [ -x "$HOME/.local/bin/rattle-elf2exe" ]; then
    run_ok "rattle-elf2exe converts ELF to PE32+" "$HOME/.local/bin/rattle-elf2exe" "$W/t3" "$W/t3.exe"
    check_has "t3.exe is PE32+ console x86-64" "$(file -b "$W/t3.exe")" "PE32+ executable (console) x86-64"
fi

echo "=== 4. FFI: holle-math-kernel link (R_X86_64_PLT32) ==="
run_ok "t4.rt compiles" "$HIP" "$T/t4.rt" -o "$W/t4.o"
run_ok "t4 links with libholle_math_kernel.a" gcc -o "$W/t4" "$W/t4.o" "$T/driver4.c" -L "$K" -l holle_math_kernel
t4_out=$("$W/t4")
check_eq "t4 runs: holle_liquid_cache_version()=1" "$t4_out" "1"

echo "=== 5. FFI: structs, pointers, slices (Holle CPU caps + weights) ==="
run_ok "ffi.rt compiles and verifies" "$HIP" "$T/ffi.rt" -o "$W/ffi.o"
run_ok "ffi links with libholle_math_kernel.a" gcc -o "$W/ffi" "$W/ffi.o" "$T/driver_ffi.c" -L "$K" -l holle_math_kernel -lm -lpthread
ffi_out=$("$W/ffi")
check_eq "ffi runs (caps + weights + f32 slice)" "$ffi_out" "cache_line=64 weights=284 slice=7.00"

echo "=== 6. f32/f64 native XMM codegen ==="
run_ok "floats.rt compiles" "$HIP" "$T/floats.rt" -o "$W/floats.o"
dis=$(objdump -d "$W/floats.o")
check_has "emits addss (f32 add)" "$dis" "addss"
check_has "emits mulsd (f64 mul)" "$dis" "mulsd"
check_has "emits ucomisd (f64 compare)" "$dis" "ucomisd"
check_has "emits cvtss2sd (f32 -> f64)" "$dis" "cvtss2sd"
run_ok "link floats driver" gcc -o "$W/floats" "$W/floats.o" "$T/driver_floats.c"
floats_out=$("$W/floats")
check_eq "f32/f64 args, returns, arithmetic, comparisons" "$floats_out" "3.75 3.00 9.50 4.00 -3.25 1 1.50"

echo "=== 7. Structs, pointers, slices, memory writes ==="
run_ok "structs.rt compiles and verifies" "$HIP" "$T/structs.rt" -o "$W/structs.o"
run_ok "link structs driver" gcc -o "$W/structs" "$W/structs.o" "$T/driver_structs.c"
structs_out=$("$W/structs")
check_eq "struct layout, pointer write, slice FFI" "$structs_out" "107.00 42 42 27 1005"

echo "=== 8. Loop invariants, pointer/capacity obligations, proof ==="
out=$("$HIP" "$T/loops.rt" -o "$W/loops.o" --emit-proof 2>&1)
rc=$?
check_eq "loops.rt verifies (exit 0)" "$rc" "0"
check_has "invariant entry proof" "$out" "[Invariant/Entry]"
check_has "invariant preservation proof" "$out" "[Invariant/Preservation]"
check_has "invariant exit fact" "$out" "[Invariant/Exit]"
check_has "pointer non-null proof" "$out" "[Pointer/Logic]"
check_has "capacity/len bound proof" "$out" "[Capacity]"
check_has "Fourier-Motzkin linear proof" "$out" "Fourier-Motzkin"
check_has "affine interval analysis" "$out" "Affine-Interval"
run_ok "link loops driver" gcc -o "$W/loops" "$W/loops.o" "$T/driver_loops.c"
loops_out=$("$W/loops")
check_eq "while/for loops with arrays, pointers and invariants" "$loops_out" "45 100 10 18"
if [ -s "$W/loops.proof" ] && grep -qF "preserved by loop body" "$W/loops.proof"; then
    pass "loops.proof contains invariant preservation steps"
else
    fail "loops.proof contains invariant preservation steps"
fi

echo "=== 9. FFI capacity contract offset + len <= cap ==="
out=$("$HIP" "$T/ffi_ok.rt" -o "$W/ffi_ok.o" --emit-proof 2>&1)
rc=$?
check_eq "ffi_ok.rt verifies (exit 0)" "$rc" "0"
check_has "FFI capacity obligation proved" "$out" "[FFI Capacity] offset + len <= cap proven for call sum_ptr"
check_has "FFI pointer non-null proved" "$out" "[Pointer/FFI]"
run_ok "link ffi capacity driver" gcc -o "$W/ffi_ok" "$W/ffi_ok.o" "$T/driver_cap.c"
ffi_ok_out=$("$W/ffi_ok")
check_eq "ffi_ok runs: sum of a[1..3]" "$ffi_ok_out" "5"

echo "=== 10. System V ABI stress: structs/arrays by value, stack args, sret ==="
run_ok "abi.rt compiles and verifies" "$HIP" "$T/abi.rt" -o "$W/abi.o"
run_ok "link abi driver" gcc -o "$W/abi" "$W/abi.o" "$T/driver_abi.c"
abi_out=$("$W/abi")
check_eq "8 GP args overflow + 9 XMM args overflow" \
    "$(line "$abi_out" 1)" "sum8=108 sum9f=126.0 mix=55.0"
check_eq "by-value aggregate classes (INT/SSE/MEMORY)" \
    "$(line "$abi_out" 2)" "pt=6,7 big=1,2,3 md=1.5,4 quad=5,6 bf=1.0,2.0,3.0"
check_eq "12-16 byte aggregates in registers (GP/SSE/mixed)" \
    "$(line "$abi_out" 3)" "triple=7,8,9 f3=1.0,2.0,3.0 inner=1,2,0.50,0.25 array=1.50,2.50,3.25"
check_eq "compiled <-> C calls across all classes" \
    "$(line "$abi_out" 4)" "calls: 204 285.0 13 140 9.5 11.8 3700 7.5 2333 123 321.0 3.8 7.2 67 5.5 310 321 6.0"
check_eq "slice returned in rax/rdx" \
    "$(line "$abi_out" 5)" "pass_slice: p_ok=1 n=3 sum=24"
check_eq "17 mixed register+stack args both directions" \
    "$(line "$abi_out" 6)" "many_mixed=153.0 c_many=153.0"
check_eq "sret hidden pointer + stack aggregate parameter" \
    "$(line "$abi_out" 7)" "sret_mixed=1.5,3.0,23.0"

echo "=== 11. Core semantics: recursion, conversions, for-over-slice, nested loops ==="
run_ok "core.rt compiles and verifies" "$HIP" "$T/core.rt" -o "$W/core.o"
run_ok "link core driver" gcc -o "$W/core" "$W/core.o" "$T/driver_core.c"
core_out=$("$W/core")
check_eq "recursion, i64->f64, f32 compares, negative literals" \
    "$(line "$core_out" 1)" "fact=720 cvt=3.50 cmp(1,2)=35 cmp(2,2)=26 cmp(3,2)=44 neg=-1.50"
check_eq "for over slice, branches, arrays of structs, nested loops" \
    "$(line "$core_out" 2)" "for_slice=15 choose=1.25,-2.50 vec=11.50 nested=16 add3=6 abs=3.50,2.50"

echo "=== 12. Direct linking mode (-L/-l) ==="
rm -f "$W/mainlink" "$W/mainlink.hip.o"
run_ok "direct link with -L/-l succeeds" "$HIP" "$T/mainlink.rt" -o "$W/mainlink" -L "$K" -l holle_math_kernel
run_ok "direct-linked main runs and returns 0" "$W/mainlink"
if [ ! -e "$W/mainlink.hip.o" ]; then
    pass "temporary object file cleaned up"
else
    fail "temporary object file cleaned up"
fi

echo "=== 13. CLI metadata ==="
ver=$("$HIP" --version 2>&1)
check_has "version 1.0.0" "$ver" "version 1.0.0"
check_has "credit Aggregat 4 (Chile)" "$ver" "Aggregat 4 (Chile)"

echo
echo "=== SUMMARY: $PASS passed, $FAIL failed ==="
if [ "$FAIL" -ne 0 ]; then
    exit 1
fi
exit 0
