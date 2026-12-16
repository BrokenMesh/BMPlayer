// Records build information and embeds the icon into the Windows executable.
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
}

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=.git/logs/HEAD");

    // Commit time orders builds for the updater; uncommitted builds use the build time.
    let time = git(&["log", "-1", "--format=%ct"]).and_then(|s| s.parse::<u64>().ok()).unwrap_or_else(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
    });
    let commit = git(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_else(|| "dev".into());
    println!("cargo:rustc-env=BMPLAYER_BUILD_TIME={time}");
    println!("cargo:rustc-env=BMPLAYER_COMMIT={commit}");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "BMPlayer");
        res.set("FileDescription", "BMPlayer media player");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed icon: {e}");
        }
    }
}
