use std::fs::OpenOptions;
use std::os::fd::AsRawFd;
use colored::Colorize;
use dynasmrt::x64::Assembler;
use dynasmrt::{dynasm, DynasmLabelApi, AssemblyOffset, DynasmApi, ExecutableBuffer};
use mmap::{MemoryMap, MapOption};
use log::*;

use preloader::*;
use brol::affinity::run_on_test_core;
use brol::caching::{self, CheckMtUcType};
use brol::physmem;
use brol::config::*;
use brol::perf_x86::count;

//x86 only
//Loads short generated instruction traces in the cache and overwrites them in
//memory through physical memory aliasing (experiment 1 and 2 in the paper)

//Usage: ./target/release/brol_instruction_loader <alias_mask> <cl_start> <cl_count> <output_file>
//The meaning of <cl_start> and <cl_count> depends on the selected
//experiment (see the code)

fn main() {
  let args: Vec<_> = std::env::args().collect();
  assert!(args.len() == 5);
  let alias_mask = PhysAddrT::from_str_radix(&args[1][2..], 16).unwrap();
  let cl_start = args[2].parse::<usize>().unwrap();
  let cl_count = args[3].parse::<usize>().unwrap();
  let results_file = &args[4];

  let mut perf = loader_init();

  ////Make all currently loaded code as UC
  //Do this before generating or mapping the test code and before allocating
  //the trash map
  caching::make_code_uncached();
  //Mark the module code as UC
  caching::make_module_uncached();

  ////Generate the (cacheable) test code where each cache line sets a
  //different bit
  info!("Generating test code");
  let mut ops = Assembler::new().unwrap();
  dynasm!(ops; .arch x64);
  //let start_offset = ops.offset(); //should be 0
  assert!(ops.offset().0 == 0);
  //These are the different experiments:
  //  - 1. plain straight line code for easy tests
  //  - 2. straight line code counting hits (experiment 1 in paper)
  //  - 3. loop code counting hits (experiment 2 in the paper)
  //generate_plain_cl_code(&mut ops, cl_count, &INC_RAX); //1
  //let (cl_itr_start_offset, _cl_itr_end_offset) = generate_strainst_cl_code(&mut ops, cl_start, cl_count); //2
  generate_loop_cl_code(&mut ops, 9, 5, 5, cl_count, &INC_EDX, &INC_EAX, &EAX_EDX_TO_RAX); //3
  let buf = ops.finalize().unwrap();
  let buf_len = buf.len();

  info!("Generating alt test code");
  //Change the simple test code to not set the bit for that cache line
  let mut ops = Assembler::new().unwrap();
  //generate_plain_cl_code(&mut ops, cl_count, &DEC_RAX); //1
  //generate_alt_straight_cl_code(&mut ops, cl_start, cl_count); //2
  generate_loop_cl_code(&mut ops, 9, 5, 5, cl_count, &DEC_EDX, &DEC_EAX, &EAX_EDX_TO_RAX); //3
  let alt_buf = ops.finalize().unwrap();
  assert!(alt_buf.len() == buf_len as usize);

  //We move the code to a physical and virtual region aligned to
  //TRASH_BLOCK_SIZE so the cache set bits are equal in the virt and phys addr
  //So we can do PI and VI eviction
  //let code_map = align_mapping(VIRT_CODE_START, PHYS_CODE_START, buf);
  //let start_ptr = code_map.data() as u64;
  let start_ptr = buf.ptr(AssemblyOffset(0)) as usize;
  let test_code_fn =
    unsafe {std::mem::transmute::<usize, extern "C" fn() -> u64>(start_ptr)};

  /*
  if buf_len > L1I_SIZE {
    warn!("Code size ({} KiB) is larger than L1i size! \
    Enter anything to continue", buf_len as f64 / KiB!(1) as f64);
    std::io::stdin().read_line(&mut String::new()).unwrap();
  }
  */

  //Construct ranges
  let end_ptr = start_ptr + buf_len;
  let test_code_pages = (start_ptr..end_ptr).step_by(PAGE_SIZE);
  let test_code_page_pg_count =
    round_up_boundary!(buf_len, PAGE_SIZE) >> PAGE_SIZE_BITS;
  let test_code_phys_pages: Vec<_> =
    test_code_pages.clone().map(|x| physmem::virt_to_phys_ptedit(x)).collect();
  let test_code_phys_aliases: Vec<_> =
    test_code_phys_pages.iter().map(|x| x ^ alias_mask).collect();
  let test_code_cache_lines = (start_ptr..end_ptr).step_by(CACHE_LINE_SIZE);
  info!("Test code allocated in {:#x} - {:#x} ({} pages)", start_ptr,
    end_ptr, test_code_page_pg_count);
  assert!(caching::check_uc(test_code_pages.clone(), CheckMtUcType::AllNotUc));

  ////Flush all caches
  //So we do not have to deal with the cache eviction strategy to load the
  //code in cache
  caching::flush_all();

  ////Cache loading
  //The generated code is the only cachable code left
  //EXCEPT for kernel code!!
  info!("Loading test code in caches");
  let (result_preload, cnt_preload) = count(&mut perf, || run_on_test_core(|| {
    //Load in L1i
    let result = test_code_fn();
    //Load in L1d
    //test_code_page_range.clone().for_each(|page| {
    //  unsafe {std::ptr::read_volatile(page as *const u64);}
    //});
    result
  }));
  let s = format!("func ret value (mem & cache): {:#x}", result_preload);
  info!("{}", s.yellow());

  ////Destroy the memory content
  //Do this after wbinvd so the original code is present in memory
  info!("Changing memory contents through physical aliases");
  alt_buf.chunks(PAGE_SIZE).enumerate().for_each(|(i,x)| {
    physmem::write_frames_kernel(test_code_phys_aliases[i], x);
    //flushed and mfenced
  });

  ////Run measurements
  info!("Starting measurements");
  //Run from cache
  //Tested: fn calls and closure do not add extra instructions
  let (result_cache, cnt_cache) = count(&mut perf, || run_on_test_core(|| {
      let result = test_code_fn();
      //let mut tmp: u64;
      //unsafe {std::arch::asm!("", out("rax") tmp)};
      result
  }));
  let s = format!("func ret value (cache): {:#x}", result_cache);
  info!("{}", s.red());

  /*
  //Identify which cache lines were evicted by inspecting which bit was not set
  let diff = result_preload ^ result_cache;
  let base = format!("func ret value (cache): {:#x}", result_cache);
  if diff == 0 {
    info!("{}", format!("{} (no diff)", base).green());
  } else {
    info!("{}", format!("{} (diff = {:#x}, {} cache lines)",
      base, diff, diff.count_ones()).red());

    //Cache line indices go from MSBit to LSBit
    info!("Evicted cache lines at: (generated code base: {:#x})", start_ptr);
    for line_idx in 0..64 /*CL_ITR_CODE_COUNT*/ {
      if diff & (1 << (63 - line_idx)) == 1 {
        let virt_addr = start_ptr as usize +
          cl_itr_start_offset.0 + (line_idx * CACHE_LINE_SIZE);
        info!("  {:#x}, offset {:#x}, L1i cache set {}, cl_itr line {}",
          virt_addr, virt_addr - start_ptr,
          //The set bits in L1i are all within page bits
          (virt_addr & CACHE_SET_MASK_L1I as usize) >> CACHE_LINE_SIZE_BITS,
          line_idx);
      }
    }
  };
  */

  caching::flush_all();

  //Run from memory
  let (result_mem, cnt_mem) =
    count(&mut perf, || run_on_test_core(|| test_code_fn()));
  let s = format!("func ret value (mem): {:#x}", result_mem);
  info!("{}", s.blue());

  //Write results
  use std::io::Write;
  //cl_count,cache&mem,cache,COUNTERS,mem,COUNTERS
  //  COUNTERS: duration,INST_RETIRED.ANY_P,FRONTEND_RETIRED.L1I_MISS
  let exists =  std::path::Path::new(results_file).exists();
  let mut f = OpenOptions::new().write(true).create(true)
    .append(true).open(results_file).unwrap();

  fn cnt_fold<T: std::fmt::Display>(cnt: &Vec<T>, prefix: &str) -> String {
    cnt.iter().map(|x| format!("{}{}", prefix, x)).collect::<Vec<_>>().join(",")
  }
  if !exists {
    //Print header
    use brol::perf_x86::COUNTER_NAMES;
    writeln!(f, "cl_count,result_preload,preload_duraction,{},result_cache,\
      cache_duraction,{},result_mem,mem_duraction,{}",
      cnt_fold(&COUNTER_NAMES, "preload_"), cnt_fold(&COUNTER_NAMES, "cache_"),
      cnt_fold(&COUNTER_NAMES, "mem_")).unwrap();
  }
  //Print results
  writeln!(f, "{},{:#x},{},{:#x},{},{:#x},{}",
    cl_count, result_preload, cnt_fold(&cnt_preload, ""), result_cache,
    cnt_fold(&cnt_cache, ""), result_mem, cnt_fold(&cnt_mem, "")).unwrap();

  ////Cleanup
  //println!("{:#x}", code_map.data() as u64);
}

fn align_mapping(
  virt_addr: u64, phys_addr: PhysAddrT, buf: ExecutableBuffer
) -> MemoryMap {
  let mapping_size = round_up_boundary!(buf.len(), PAGE_SIZE);

  nix::ioctl_write_ptr!(alloc_phys_ioctl, 0, 0, AllocPhysData);
  let file = std::fs::OpenOptions::new()
    .write(true).read(true).open(DEV_ALLOC_PHYS).unwrap();
  let v = [phys_addr];
  let alloc_phys_data = AllocPhysData {
    len: 1,
    block_size: mapping_size as libc::c_uint,
    addrs: v.as_ptr() as *const PhysAddrT,
  };
  unsafe {alloc_phys_ioctl(file.as_raw_fd(), &alloc_phys_data).unwrap()};

  let mapping = MemoryMap::new(mapping_size,
    &[MapOption::MapReadable, MapOption::MapWritable, MapOption::MapExecutable,
      MapOption::MapNonStandardFlags(libc::MAP_SHARED), //put before others!
      MapOption::MapAddr(virt_addr as *const u8),
      MapOption::MapFd(file.as_raw_fd())
    ])
    .expect("Could not map cache trash pages");
  std::mem::drop(file);
  assert!(mapping.data() as usize == VIRT_CODE_START);

  //Copy the original content to the aligned pages
  unsafe {std::ptr::copy_nonoverlapping(
    buf.ptr(AssemblyOffset(0)) as *const u8, mapping.data(), buf.len())};

  //Check for mistakes in the kernel module
  for i in (0..mapping_size).step_by(PAGE_SIZE) {
    let virt = mapping.data() as usize + i;
    let phys = PHYS_CODE_START + i as PhysAddrT;
    let actual_phys = physmem::virt_to_phys_ptedit(virt);
    println!("V{:#x}, P{:#x}", virt, actual_phys);
    assert!(actual_phys == phys,
      "Kernel module mistake: phys region is not contiguous, V#{:x}, P#{:x}",
      virt, actual_phys);
  }

  mapping
  //Drop arg:buf
}

//Generate an inst sequence that fills args:cl_count cache lines with insts
//The cache lines between indices arg:cl_start and arg:cl_start+64 contain a
//single instruction which sets one bit in a register (the cl_itr code)
//The first cache line (lowest address) sets the MSBit, the last sets the LSBit
//Those cache lines are further padded with nops
//The return value in RAX contains the bits set by this cl_itr interval
//We use a combination of two 32-bit register to get a 64-bit reading bcs there
//is no "or reg64, imm64" instruction (there is "or reg64, imm32" but the imm
//gets sign-extended)
//The instructions outside the cl_itr code do something useless
//Arg:cl_count includes the 64 cl_itr cache lines
pub fn generate_straight_cl_code(
  ops: &mut Assembler, cl_start: usize, cl_count: usize
) -> (AssemblyOffset, AssemblyOffset) {
  const CL_ITR_CODE_COUNT: usize = 64;
  info!("Generating cl_itr code to test CLs [{},{}[, cl_count = {}",
    cl_start, cl_start + CL_ITR_CODE_COUNT, cl_count);

  assert!(cl_count >= cl_start + CL_ITR_CODE_COUNT);

  //Prologue (1 CL, 64 byte)
  //Spilling rax not required bcs is caller-saved
  let start = ops.offset().0;
  dynasm!(ops; xor rax, rax); //3 byte
  dynasm!(ops; xor rcx, rcx); //3 byte
  dynasm!(ops; xor rdx, rdx); //3 byte
  nop_align(ops, CACHE_LINE_SIZE);

  //Useless code before measurement
  for _ in 0..cl_start {ops.extend(ADD_RAX_1_CL.iter().flatten());}

  //Cl_itr code for the first 32-bit reg
  //This code spans (and, therefore, checks) 64 cache lines (= 4KiB)
  let cl_itr_start_offset = ops.offset();
  for i in (0..32).rev() {
    //"or ecx, i", 6 byte
    ops.extend(OR_ECX_BASE.into_iter().chain((1u32 << i).to_le_bytes()));
    nop_align(ops, CACHE_LINE_SIZE);
  }
  //Cl_itr code for the second 32-bit reg
  for i in (0..32).rev() {
    //"or edx, i", 6 byte
    ops.extend(OR_EDX_BASE.into_iter().chain((1u32 << i).to_le_bytes()));
    nop_align(ops, CACHE_LINE_SIZE);
  }
  let cl_itr_end_offset = ops.offset();
  assert!(cl_itr_end_offset.0 - cl_itr_start_offset.0 ==
    CL_ITR_CODE_COUNT * CACHE_LINE_SIZE);

  //Useless code after measurement
  for _ in (cl_start + CL_ITR_CODE_COUNT)..cl_count {
    ops.extend(ADD_RAX_1_CL.iter().flatten());
  }

  //Combine the partial result in RAX
  dynasm!(ops; mov eax, ecx); //2 byte
  dynasm!(ops; shl rax, 32); //4 byte
  dynasm!(ops; add rax, rdx); //3 byte
  dynasm!(ops; ret); //1 byte
  let end = ops.offset().0;

  let tot = (end - start) as f32;
  let cl_tot = (cl_itr_end_offset.0 - cl_itr_start_offset.0) as f32;
  info!("Total generated code size: {} bytes ({} CLs) ({}% if L1i), \
    cl_itr code size: {} bytes ({} CLs) ({}% of L1i)",
    tot, tot / CACHE_LINE_SIZE as f32, (tot / L1I_SIZE as f32) * 100.0,
    cl_tot, cl_tot / CACHE_LINE_SIZE as f32, (cl_tot / L1I_SIZE as f32) * 100.0);

  (cl_itr_start_offset, cl_itr_end_offset)
}

pub fn generate_alt_cl_itr_code(
  ops: &mut Assembler, cl_start: usize, cl_count: usize
) -> (AssemblyOffset, AssemblyOffset) {
  //Generate baseline
  let (s, e) = generate_straight_cl_code(ops, cl_start, cl_count);

  //Make the alterations to the cl_itr code
  assert!(OR_ECX_BASE.len() == OR_EDX_BASE.len());
  for i in ((s.0 + OR_ECX_BASE.len())..e.0).step_by(CACHE_LINE_SIZE) {
    let mut modifier = ops.alter_uncommitted();
    modifier.goto(AssemblyOffset(i));
    modifier.check_exact(AssemblyOffset(i)).unwrap();
    modifier.extend(0u32.to_le_bytes().iter()); //Overwrites existing values
  }

  (s, e)
}

//Generate an inst sequence that fills args:cl_count cache lines with arg:code
//The remainder of the line is padded with nops
//The return value in RAX contains the result
pub fn generate_plain_cl_code(
  ops: &mut Assembler, cl_count: usize, code: &[u8]
) {
  info!("Generating plain cache line code, cl_count = {}", cl_count);
  assert!(code.len() <= 64);

  //Prologue (1 CL, 64 byte)
  //Spilling rax not required bcs is caller-saved
  let start = ops.offset().0;
  dynasm!(ops; xor rax, rax); //3 byte
  nop_align(ops, CACHE_LINE_SIZE);

  //Fill with code
  for _ in 0..cl_count {
    ops.extend(code.iter());
    nop_align(ops, CACHE_LINE_SIZE);
    //nop_align(ops, PAGE_SIZE);
  }

  dynasm!(ops; ret); //1 byte
  nop_align(ops, CACHE_LINE_SIZE); //To have a rounded reported number of full CLs
  let end = ops.offset().0;

  let tot = (end - start) as f32;
  info!("Generated code size: {} bytes ({} CLs) ({}% if L1i)",
    tot, tot / CACHE_LINE_SIZE as f32, (tot / L1I_SIZE as f32) * 100.0) ;
}

pub fn generate_loop_cl_code(
  ops: &mut Assembler, out_count: usize, in_loop_count: usize, itr_count: usize,
  times_count: usize, loop_code: &[u8], out_code: &[u8], final_code: &[u8]
) {
  info!("Generating loop cache line code, \
    out_count = {}, in_loop_count = {}, times_count = {}",
    out_count, in_loop_count, times_count);
  assert!(loop_code.len() <= 64 &&  out_code.len() <= 64);
  //So results fit in one 64 bit reg
  assert!(out_count * times_count < u32::MAX as usize &&
    in_loop_count * times_count * itr_count < u32::MAX as usize);

  //Prologue (1 CL, 64 byte)
  //Spilling rax and rdx not required bcs is caller-saved
  let start = ops.offset().0;
  dynasm!(ops; xor rax, rax; xor rdx, rdx); //6 byte
  nop_align(ops, CACHE_LINE_SIZE);

  for _ in 0..times_count {
    //Fill with code
    for _ in 0..out_count {
      ops.extend(out_code.iter());
      nop_align(ops, CACHE_LINE_SIZE);
    }

    //Loop code
    dynasm!(ops;
      mov rcx, QWORD itr_count as i64;
      //L3:
      lea r11, [rip]
    );
    nop_align(ops, CACHE_LINE_SIZE);

    for _ in 0..in_loop_count {
      ops.extend(loop_code.iter());
      nop_align(ops, CACHE_LINE_SIZE);
    }
    dynasm!(ops;
      dec rcx;
      //jnz <L3
      jz >L4;
      jmp r11;
      L4:
    );
    nop_align(ops, CACHE_LINE_SIZE);
  }

  ops.extend(final_code.iter());
  dynasm!(ops; ret); //1 bytes
  nop_align(ops, CACHE_LINE_SIZE); //To have a rounded reported number of full CLs
  let end = ops.offset().0;

  let tot = (end - start) as f32;
  info!("Generated code size: {} bytes ({} CLs) ({}% if L1i)",
    tot, tot / CACHE_LINE_SIZE as f32, (tot / L1I_SIZE as f32) * 100.0) ;
}

//Assembler::offset is the next insertion index and starts at 0
pub fn nop_align(ops: &mut Assembler, boundary: usize) {
  let space = (boundary - ops.offset().0 % boundary) % boundary;
  assert!(space % NOP.len() == 0);
  for _ in (0..space).step_by(NOP.len()) {
    ops.extend(NOP);
  }
}

