use colored::Colorize;
use log::*;
use perfcnt::AbstractPerfCounter;
use perfcnt::PerfCounter;

use preloader::*;
use brol::caching::CheckMtUcType;
use brol::affinity::run_on_test_core;
use brol::allocate_page;
use brol::caching;
use brol::perf_x86::count;
use brol::physmem;
use brol::utils::*;
use brol::config::*;
use brol::virt_to_phys;

//Ugly unsafe globals to use in the signal handler
static mut COUNTERS: *mut PerfCounter = std::ptr::null_mut();
static mut COUNTERS_LEN: usize = 0;

//x86 only
//Load an existing binary in the cache and overwrite them in memory through
//physical memory aliasing (experiment 3 in the paper)

//Usage: ./target/release/brol_binary_loader <alias_mask> <program_bin_path> <program_args>
//Denote emtpy program args with ""

fn main() {
  let args: Vec<_> = std::env::args().collect();
  assert!(args.len() == 4);
  let alias_mask = PhysAddrT::from_str_radix(&args[1][2..], 16).unwrap();
  let test_bin_path = args[2].parse::<String>().unwrap();
  //Surround the command args with quotes
  let test_bin_args: Vec<_> = args[3].split(" ").filter(|x| *x != "").collect();

  let mut counters = loader_init();

  ////Make all currently loaded code as UC
  //Do this before generating or mapping the test code and before allocating
  //the trash map
  caching::make_code_uncached();
  //Mark the module code as UC
  caching::make_module_uncached();

  ////Load the (cacheable) test code from the executable file
  //In a seperate script (perf_binary_cache_size.py), we trace the code path
  //and collect the unique code addresses to find the run-time code size
  info!("Mapping test code from file {}", test_bin_path);
  let (dylib, test_code_fn, test_code_fn_ptr) =
    map_executable_and_get_main(&test_bin_path, &test_bin_args);
  //Get the start and length of the code region
  let ranges = get_own_virt_pages(&format!("r-xp.*"))
    .collect::<rangemap::set::RangeSet<usize>>();
  let range = ranges.get(&test_code_fn_ptr).unwrap();
  let start_ptr = range.start;
  assert!(start_ptr % PAGE_SIZE == 0);
  let buf_len = range.end - range.start;
  info!("Code segment with main function at 0x{:x}-0x{:x}",
    range.start, range.end);

  info!("Generating destruction page");
  let (_, int3_page) = allocate_page();
  unsafe {std::ptr::write_bytes(int3_page.data(), INT3, PAGE_SIZE)};

  unsafe {
    COUNTERS = counters.as_mut_ptr();
    COUNTERS_LEN = counters.len()
  };

  //Catch SIGTRAP (by int3)
  fn sigtrap_handler(signum: libc::c_int) {
    println!("Caught signal {}", signum);

    //Small(?) disturbances due to signal code
    let counters =
      unsafe {std::slice::from_raw_parts_mut(COUNTERS, COUNTERS_LEN)};
    counters.iter().for_each(|pc| pc.stop().expect("Stop counter fail"));
    let mut exit_code = -1;
    info!("Results:");
    counters.iter_mut().enumerate().for_each(|(i,pc)| {
      let value = pc.read().unwrap();
      info!("  {} = {}", brol::perf_x86::COUNTER_NAMES[i], value);
      if i == 0 && value < 1000 {
        println!("Failed at startup");
        exit_code = -2;
      }
    });

    clear_page_cache();
    std::process::exit(exit_code);
  }
  unsafe {libc::signal(libc::SIGTRAP, sigtrap_handler as *const() as usize)};

  //Construct ranges
  let end_ptr = start_ptr + buf_len;
  let test_code_pages = (start_ptr..end_ptr).step_by(PAGE_SIZE);
  let test_code_page_pg_count =
    round_up_boundary!(buf_len, PAGE_SIZE) >> PAGE_SIZE_BITS;
  let test_code_phys_pages: Vec<_> =
    test_code_pages.clone().map(|x| virt_to_phys(x)).collect();
  let test_code_phys_aliases: Vec<_> =
    test_code_phys_pages.iter().map(|x| x ^ alias_mask).collect();
  let test_code_cache_lines = (start_ptr..end_ptr).step_by(CACHE_LINE_SIZE);
  info!("Test code allocated in 0x{:x} - 0x{:x} ({} pages)", start_ptr,
    end_ptr, test_code_page_pg_count);
  assert!(caching::check_uc(test_code_pages.clone(), CheckMtUcType::AllNotUc));

  /*
  //Marking the test code RWX
  unsafe {assert!(libc::mprotect(start_ptr as *mut libc::c_void,
    test_code_page_pg_count * PAGE_SIZE,
    libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC) == 0)};
  */

  ////Flush all caches
  //So we do not have to deal with the cache eviction strategy to load the
  //code in cache
  caching::flush_all();

  ////Cache loading
  //The generated code is the only cacheable code left
  //EXCEPT for kernel code!!
  info!("Loading test code in caches");
  let (result_preload, cnt_preload) =
    count(&mut counters, || run_on_test_core(|| test_code_fn()));
  let s = format!("func ret value (mem & cache): 0x{:x}", result_preload);
  info!("{}", s.yellow());

  ////Destroy the memory content
  info!("Changing memory contents through physical aliases");
  //Replace the program code pages with an int3 (0xcc) page
  //Either keep fini in tact, or forget the dylib after its use, or
  //dlopen with RTLD_NODELETE
  test_code_phys_aliases.iter().for_each(|x| {
    physmem::write_frames_kernel(*x, int3_page.as_slice());
  });

  //At the location of the main function we put an early return with exit code
  //Check that we don't cross the page boundary
  //assert!(test_code_fn_ptr as usize % PAGE_SIZE > XOR_RAX_INC_RAX_RET.len());
  //unsafe {
  //  let addr = int3_page.data() as usize + test_code_fn_ptr % PAGE_SIZE;
  //  std::ptr::write_volatile(addr as *mut [u8; 7], XOR_RAX_INC_RAX_RET);
  //};
  //let idx =
  //  ((test_code_fn_ptr & PAGE_ALIGN_MASK) - start_ptr) as usize / PAGE_SIZE;
  //physmem::write_frames_kernel(test_code_phys_aliases[idx], int3_page.as_slice());
  //=> the cached code was evicted if either execution hits an int3 or if it
  //returns 0x1

  ////Run measurements
  info!("Starting measurements");
  //Run from cache
  //Tested: fn calls and closure do not add extra instructions
  let (result_cache, cnt_cache) =
    count(&mut counters, || run_on_test_core(|| test_code_fn()));
  let s = format!("func ret value (cache): 0x{:x}", result_cache);
  info!("{}", s.red());

  /*
  //Run from memory (should hit int3 immediately)
  caching::flush_all();

  //Run from memory
  let (result_mem, cnt_mem) =
    count(&mut counters, || run_on_test_core(|| test_code_fn()));
  let s = format!("func ret value (mem): 0x{:x}", result_mem);
  info!("{}", s.blue());
  */

  ////Cleanup
  //Keep the mapped executable around until the end
  println!("0x{:x}", dylib.base());

  //When using test code loaded from a file, the changes through aliases change
  //the memory without the OS's knowledge, and they are preserved in the page
  //cache at program exit bcs the OS thinks there were no changes
  //Therefore, clear the page cache so next invocations load a fresh image from
  //the file
  clear_page_cache();

}

type MainFnTy = extern "C" fn(libc::c_int, *const *const libc::c_char) -> i32;

#[cfg(target_arch = "x86_64")]
pub fn map_executable_and_get_main(path: &str, args: &[&str])
  -> (dlopen_rs::Dylib, impl Fn() -> i32, usize)
{
  use std::{ffi::CString, fs::File, io::Read};
  use dlopen_rs::{ElfLibrary, OpenFlags};

  //dlopen-rs can map and relocate pie executables as well (normal dlopen
  //can only open shared libraries) but it has issues with relative
  //relocations (.relr.dyn)
  //In Fedora 41, the following libraries have this type of relocation and are
  //used by coreutils:
  //  - /lib64/libpcre2-8.so.0
  //  - /lib64/libselinux.so.1
  //  - /lib64/libcap.so.2
  //  --> use "./configure --without-selinux --disable-libcap" to exclude
  //  - /lib64/libcrypto.so.3
  //  - /lib64/libz.so.1
  //  --> no way around libz, could use "--with-openssl=no" to exclude from
  //      hash functions
  //Is the problem only when they are used to relocate entries in .init_array?

  dlopen_rs::init();

  //Map binary and resolve all symbol refs
  let mut file = File::open(path).unwrap();
  let mut bytes = Vec::new();
  file.read_to_end(&mut bytes).unwrap();
  let bin =
    ElfLibrary::dlopen_from_binary(&bytes, path,
      OpenFlags::RTLD_LOCAL | OpenFlags::RTLD_NOW | OpenFlags::RTLD_NODELETE)
    .unwrap();
  //So mods are not written back to file
  //EDIT: doesnt matter bcs file is not mapped but read
  std::mem::drop(file);

  //Get main function
  let main_fn = *unsafe {bin.get::<MainFnTy>("main").unwrap()};
  let init_fn = *unsafe {bin.get::<fn()>("init_dienen_brol").unwrap()};

  let main_fn_ptr = main_fn as *const MainFnTy as usize;
  info!("Mapped executable {}, main function at 0x{:x}",
    path, main_fn_ptr);

  //Construct arguments
  let t: Vec<CString> =
    args.iter().map(|x| CString::new(*x).unwrap()).collect();
  let mut argv = vec![std::ptr::null(); args.len() + 2];
  argv[0] = CString::new("").unwrap().into_raw() as *const u8;
  t.into_iter().enumerate()
    .for_each(|(i, x)| argv[i + 1] = x.into_raw() as *const u8);
  //No CString::from_raw required bcs we want to keep them allocated as long
  //as the binary runs (the loader exits when the binary exits)

  //Call init
  init_fn();

  (bin, move || {
    main_fn((argv.len() - 1) as i32, argv.as_ptr() as *const *const i8)
  }, main_fn_ptr)
}
