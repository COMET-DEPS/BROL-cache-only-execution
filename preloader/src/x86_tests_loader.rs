use colored::Colorize;
use dynasmrt::dynasm;
use dynasmrt::x64::X64Relocation;
use dynasmrt::Assembler;
use dynasmrt::DynasmApi;
use log::*;

use preloader::*;
use brol::affinity::run_on_test_core;
use brol::caching::CheckMtUcType;
use brol::perf_x86::count;
use brol::caching;
use brol::config::*;
use brol::physmem;

//This code is a minimal framework with a basic BROL workflow meant to extend
//for specialized experiments
//The baseline loads a short generated instruction trace in the cache and
//overwrites it in memory through physical memory aliasing on x86
//This code contains more experimental parts and does not support any
//experiment presented in the paper

//Usage: ./target/release/brol_x86_tests_loader <alias_mask>

fn main() {
  let args: Vec<_> = std::env::args().collect();
  assert!(args.len() == 2);
  let alias_mask = PhysAddrT::from_str_radix(&args[1][2..], 16).unwrap();
  println!("alias mask 0x{:x}", alias_mask);

  let mut perf = loader_init();

  ////Make all currently loaded code as UC
  //Also the generated code!
  caching::make_code_uncached();
  caching::make_module_uncached();

  ////Generate the (cacheable) test code where each cache line sets a
  //different bit
  info!("Generating test code");
  let mut ops: Assembler<X64Relocation> = Assembler::new().unwrap();
  dynasm!(ops; .arch x64);
  let start_offset = ops.offset();
  //generate_plain_cl_code(&mut ops, 20, &ADD_RAX_1);
  ops.extend(ADD_RAX_1_CL[0..15].iter().flatten());
  ops.extend([0x90, 0x90, 0x90, 0xc3].iter());
  let buf = ops.finalize().unwrap();
  let buf_len = buf.len() as usize;
  let start_ptr = buf.ptr(start_offset) as usize;
  let test_code_fn =
    unsafe {std::mem::transmute::<usize, extern "C" fn() -> u64>(start_ptr)};
    //|| unsafe {std::ptr::read_volatile(start_ptr as *const u64)};
    //unsafe {|| { for i in 0..20 {
    //  read_volatile((start_ptr + i * CACHE_LINE_SIZE as u64) as *const ())
    //}; 0}};

  if buf_len > L1I_SIZE {
    warn!("Code size ({} KiB) is larger than L1i size! \
    Enter anything to continue", buf_len as f64 / KiB!(1) as f64);
    std::io::stdin().read_line(&mut String::new()).unwrap();
  }

  //Generate the destruction code
  //Do this after the flush so the original code is present in memory
  info!("Changing memory contents through physical aliases");
  //Change the simple test code to not set the bit for that cache line
  let mut ops: Assembler<X64Relocation> = Assembler::new().unwrap();
  //generate_plain_cl_code(&mut ops, 20, &SUB_RAX_1);
  ops.extend(SUB_RAX_1_CL[0..15].iter().flatten());
  ops.extend([0x90, 0x90, 0x90, 0xc3].iter());
  let alt_buf = ops.finalize().unwrap();
  assert!(alt_buf.len() == buf_len as usize);

  //Construct ranges
  let end_ptr = start_ptr + buf_len;
  let test_code_pages = (start_ptr..end_ptr).step_by(PAGE_SIZE);
  let test_code_page_pg_count = (buf_len as usize + PAGE_SIZE - 1) / PAGE_SIZE;
  let test_code_phys_pages: Vec<_> =
    test_code_pages.clone().map(|x| physmem::virt_to_phys_ptedit(x)).collect();
  let test_code_phys_aliases: Vec<_> =
    test_code_phys_pages.iter().map(|x| x ^ alias_mask).collect();
  let test_code_cache_lines = (start_ptr..end_ptr).step_by(CACHE_LINE_SIZE);
  info!("Test code allocated in 0x{:x} - 0x{:x} ({} pages)", start_ptr,
    end_ptr, test_code_page_pg_count);
  assert!(caching::check_uc(test_code_pages.clone(), CheckMtUcType::AllNotUc));
  //assert!(test_code_cache_lines.clone().count() == 1);

  ////Flush all caches
  //So we do not have to deal with the cache eviction strategy to load the
  //code in cache
  caching::flush_all();

  ////Cache loading
  //The generated code is the only cachable code left
  //EXCEPT for kernel code!!
  info!("Loading test code in caches");
  let (result_preload, cnt_preload) =
    count(&mut perf, || run_on_test_core(|| test_code_fn()));
  info!("{}", format!("ret value (mem & cache): 0x{:x}", result_preload).yellow());

  ////Destroy the memory content
  alt_buf.chunks(PAGE_SIZE).enumerate().for_each(|(i, x)| {
    physmem::write_frames_kernel(test_code_phys_aliases[i], x);
    //flushed and mfenced
  });

  //assert!(caching::check_pat(std::iter::once(trash_map_addr), CheckType::AllNotUc));

  //let group_core = create_cpu_set_t(15);
  //run_on_core(group_core, || caching::wbinvd());

  //Validate that 'and 0xff' marks the line as modified without any real change
  //Note: mprotect flushes tlb and maybe other things as well!
  /*
  unsafe {assert!(libc::mprotect(start_ptr as *mut libc::c_void,
    test_code_page_pg_count * PAGE_SIZE,
    libc::PROT_READ | libc::PROT_WRITE) == 0)};
  unsafe {std::arch::asm!(
    "and BYTE PTR [{r}], 0xff",
    r = in(reg) start_ptr,
  )};
  unsafe {assert!(libc::mprotect(start_ptr as *mut libc::c_void,
    test_code_page_pg_count * PAGE_SIZE,
    libc::PROT_READ | libc::PROT_EXEC) == 0)};
  */

  ////Run from cache
  let (result_cache, cnt_cache) =
    count(&mut perf, || run_on_test_core(|| test_code_fn()));
  info!("{}", format!("ret value (cache): 0x{:x}", result_cache).green());

  caching::flush_all();

  ////Run from mem
  let (result_mem, cache_mem) =
    count(&mut perf, || run_on_test_core(|| test_code_fn()));
  info!("{}", format!("ret value (mem): 0x{:x}", result_mem).blue());

}


