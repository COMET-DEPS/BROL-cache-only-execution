
fn main() {
  #[cfg(target_arch = "x86_64")]
  main_x86();

  #[cfg(target_arch = "arm")]
  main_arm();
}
