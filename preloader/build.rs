
fn main() {
  //PTEditor
  //Build the kernel module and ptedit.o with `make` in the root dir
  if std::env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "x86_64" {
    println!("cargo:rustc-link-arg=../PTEditor/ptedit.o");
  }
}

