// hipatia CLI.
// Credits: Hipatia Compiler & Theorem Prover — Aggregat 4 (Chile).

use std::process::Command;

const VERSION: &str = "1.0.0";

fn print_credits() {
    println!("Hipatia Compiler & Theorem Prover — Aggregat 4 (Chile)");
    println!("version {}", VERSION);
}

fn proof_certificate(report: &hipatia::verifier::VerifyReport) -> String {
    let mut out = String::new();
    out.push_str("=== hipatia proof certificate ===\n");
    out.push_str("credit: Aggregat 4 (Chile)\n");
    out.push_str(&format!("version: {}\n", VERSION));
    out.push_str("logic: E-Graph + Poly-Solver/Sturm + Fourier-Motzkin + Affine-Intervals\n");
    for f in &report.fns {
        out.push_str(&format!("function {}\n", f.name));
        for r in &f.requires {
            out.push_str(&format!("  requires: {}\n", r));
        }
        for e in &f.ensures {
            out.push_str(&format!("  ensures: {}\n", e));
        }
        for s in &f.steps {
            out.push_str(&format!("  step: {}\n", s));
        }
    }
    out.push_str("status: VERIFIED (fail-closed)\n");
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: hipatia <entrada.rt> -o <salida> [-L <dir> -l <lib>] [--verify-only] [--emit-proof] [--dump-ir] [--version]");
        std::process::exit(1);
    }
    if args[1] == "--version" || args[1] == "-V" {
        print_credits();
        return;
    }
    let mut input: Option<String> = None;
    let mut output: Option<String> = None;
    let mut lib_dir: Option<String> = None;
    let mut lib_name: Option<String> = None;
    let mut verify_only = false;
    let mut emit_proof = false;
    let mut dump_ir = false;
    let mut i = 1;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--verify-only" => verify_only = true,
            "--emit-proof" => emit_proof = true,
            "--dump-ir" => dump_ir = true,
            "--version" | "-V" => {
                print_credits();
                return;
            }
            "-" | "--" => {}
            s if s == "-o" => {
                i += 1;
                output = Some(args[i].clone());
            }
            s if s == "-L" => {
                i += 1;
                lib_dir = Some(args[i].clone());
            }
            s if s == "-l" => {
                i += 1;
                lib_name = Some(args[i].clone());
            }
            s if s.starts_with("-o") && s.len() > 2 => {
                output = Some(s[3..].to_string());
            }
            s if !s.starts_with('-') => {
                if input.is_none() {
                    input = Some(s.to_string());
                } else {
                    eprintln!("unexpected argument {}", s);
                    std::process::exit(1);
                }
            }
            _ => {
                eprintln!("unknown option {}", a);
                std::process::exit(1);
            }
        }
        i += 1;
    }
    let input = match input {
        Some(s) => s,
        None => {
            eprintln!("missing input");
            std::process::exit(1);
        }
    };
    let src = match std::fs::read_to_string(&input) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error reading {}: {}", input, e);
            std::process::exit(1);
        }
    };
    let prog = match hipatia::parse(&src) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("parse error: {}", e);
            std::process::exit(1);
        }
    };
    let report = hipatia::verify(&prog);
    if !report.errors.is_empty() {
        for e in &report.errors {
            eprintln!("verification failed: {}", e);
        }
        std::process::exit(1);
    }
    if emit_proof {
        let cert = proof_certificate(&report);
        print!("{}", cert);
        let mut ppath = std::path::PathBuf::from(output.as_deref().unwrap_or(&input));
        ppath.set_extension("proof");
        if let Err(e) = std::fs::write(&ppath, &cert) {
            eprintln!("warning: could not write proof certificate {}: {}", ppath.display(), e);
        } else {
            println!("proof certificate written to {}", ppath.display());
        }
    }
    if dump_ir {
        for f in hipatia::compile_program(&prog) {
            println!("function {}", f.name);
            for i in &f.insts {
                println!("  {:?}", i);
            }
        }
    }
    if verify_only {
        return;
    }
    let output = match output {
        Some(s) => s,
        None => {
            eprintln!("missing -o");
            std::process::exit(1);
        }
    };
    let fns = hipatia::compile_program(&prog);
    let extern_names: Vec<String> = prog.externs.iter().map(|e| e.name.clone()).collect();
    let link_direct = lib_dir.is_some() && lib_name.is_some();
    let obj_path = if link_direct {
        format!("{}.hip.o", output)
    } else {
        output.clone()
    };
    if let Err(e) = hipatia::elf64_obj::write_object(&fns, &extern_names, &obj_path) {
        eprintln!("error writing ELF64 object: {}", e);
        std::process::exit(1);
    }
    if link_direct {
        let dir = lib_dir.unwrap();
        let lib = lib_name.unwrap();
        let mut cmd = Command::new("gcc");
        cmd.arg("-o").arg(&output).arg(&obj_path).arg("-L").arg(&dir).arg("-l").arg(&lib);
        let ok = matches!(cmd.status(), Ok(st) if st.success());
        let _ = std::fs::remove_file(&obj_path);
        if !ok {
            eprintln!("link failed");
            std::process::exit(1);
        }
    }
}
