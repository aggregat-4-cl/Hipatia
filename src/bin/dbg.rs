fn main() {
    let src = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    let prog = hipatia::parse(&src).unwrap();
    let report = hipatia::verify(&prog);
    println!("errors: {:?}", report.errors);
    for f in &report.fns {
        println!("fn {} steps: {:?}", f.name, f.steps);
    }
}
