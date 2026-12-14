use clap::Parser;
use cooldog_cli::{run_cli, Cli};

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let json_mode = cli.json;
    match run_cli(cli).await {
        Ok(out) => {
            println!("{out}");
        }
        Err(err) => {
            if json_mode {
                let payload = serde_json::json!({ "error": err });
                eprintln!("{payload}");
            } else {
                eprintln!("error: {err}");
            }
            std::process::exit(1);
        }
    }
}
