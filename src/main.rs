fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let status = aptsmith::cli::run(&args);
    aptsmith::out::flush();
    std::process::exit(status);
}
