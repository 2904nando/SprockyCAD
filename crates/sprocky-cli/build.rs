//! Bakes the build's identity into the binary so the updater knows what it is.
//! CI sets SPROCKY_COMMIT and SPROCKY_CHANNEL; local builds get "dev".

fn main() {
    println!("cargo:rustc-env=SPROCKY_TARGET={}", std::env::var("TARGET").unwrap());
    for key in ["SPROCKY_COMMIT", "SPROCKY_CHANNEL"] {
        println!("cargo:rerun-if-env-changed={key}");
        let value = std::env::var(key).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "dev".into());
        println!("cargo:rustc-env={key}={value}");
    }
}
