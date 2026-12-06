mod audio;
mod chunker;
mod models;
mod serve;
mod stt;
mod tts;
mod vad;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("models") => models::run(&args[1..]).await,
        Some("serve") => serve::run(&args[1..]).await,
        Some("send") => serve::send(&args[1..]).await,
        _ => {
            eprintln!("usage: claude-voice-engine models|serve|send ...");
            2
        }
    };
    std::process::exit(code);
}
