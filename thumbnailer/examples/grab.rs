//! Grab a thumbnail through the stream path: `cargo run -p bmthumb --example grab -- <video> <out.ppm> [size]`.
use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let size = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(256);
    let mut f = std::io::BufReader::new(std::fs::File::open(&args[1]).expect("open"));
    let t = std::time::Instant::now();
    let frame = bmthumb::grab::grab(&mut f, size, std::time::Duration::from_secs(30)).expect("grab");
    eprintln!("{}x{} in {:?}", frame.width, frame.height, t.elapsed());
    let mut out = std::fs::File::create(&args[2]).expect("create");
    write!(out, "P6\n{} {}\n255\n", frame.width, frame.height).unwrap();
    let rgb: Vec<u8> = frame.rgb0.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    out.write_all(&rgb).unwrap();
}
