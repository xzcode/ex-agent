use std::{env, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=src/sandbox_helper.rs");
    let target = env::var("TARGET").unwrap();
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("ex-agent-sandbox-helper");
    if target.contains("linux") && (target.starts_with("x86_64-") || target.starts_with("aarch64-"))
    {
        let status = Command::new(env::var_os("RUSTC").unwrap())
            .args([
                "--edition=2021",
                "--crate-name",
                "ex_agent_sandbox_helper",
                "--target",
                &target,
                "-C",
                "opt-level=2",
                "-C",
                "panic=abort",
            ])
            .arg("src/sandbox_helper.rs")
            .arg("-o")
            .arg(&output)
            .status()
            .expect("compile sandbox helper");
        assert!(status.success(), "sandbox helper compilation failed");
    } else {
        std::fs::write(output, []).unwrap();
    }
}
