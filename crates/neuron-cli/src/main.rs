use std::path::Path;

fn main() {
    let mut args = std::env::args_os();
    let _program = args.next();
    let Some(path) = args.next() else {
        eprintln!("Usage: neuron-cli inspect <legacy-neuron-profile-directory>");
        std::process::exit(2);
    };
    if path != "inspect" || args.len() != 1 {
        eprintln!("Usage: neuron-cli inspect <legacy-neuron-profile-directory>");
        std::process::exit(2);
    }
    let root = args.next().expect("checked argument count");
    match neuron_legacy::inspect_profile(Path::new(&root)) {
        Ok(report) => println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("report serialization")
        ),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
