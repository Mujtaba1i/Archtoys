// The UI is compiled into src/main.rs by slint!, which cargo can't see into: without this, a
// change in ui/ alone kept the old UI in the next build
fn main() {
    println!("cargo:rerun-if-changed=ui");
}
