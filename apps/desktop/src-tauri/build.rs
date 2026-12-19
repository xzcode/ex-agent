fn main() {
    println!("cargo:rerun-if-env-changed=EX_AGENT_BUILD_REVISION");
    tauri_build::build();
}
