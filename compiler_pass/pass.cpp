//Compile with cmake flag "-DLLVM_ENABLE_ASSERTIONS=true"
//clang -fpass-plugin=./libAffinityPass.so test.c -o test.o
//Use LTO when compiling multiple source files! (otherwise, every fn outside the compilation unit is external)

#include "llvm/IR/LegacyPassManager.h"
#include "llvm/Passes/PassBuilder.h"
#include "llvm/Passes/PassPlugin.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/IR/PassManager.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/Function.h"
#include "llvm/IR/BasicBlock.h"
#include "llvm/IR/Instruction.h"
#include "llvm/Linker/Linker.h"
#include "llvm/IRReader/IRReader.h"
#include <iostream>

using namespace llvm;

void instrumentModule(Module& M) {
  outs() << "AffinityPass runs\n";
  LLVMContext& Ctx = M.getContext();

  Type* Int32Ty = Type::getInt32Ty(Ctx);
  Type* Int64Ty = Type::getInt64Ty(Ctx);
  Type* PtrTy = PointerType::getUnqual(Ctx);
  Type* VoidTy = Type::getVoidTy(Ctx);
  Constant* Zero32 = ConstantInt::get(Int32Ty, 0);
  Constant* Zero64 = ConstantInt::get(Int64Ty, 0);

  //to_test_core & to_management_core
  FunctionType* AffinitySwitchFnTy = FunctionType::get(VoidTy, {}, false);
  FunctionCallee ToTestCoreFn =
    M.getOrInsertFunction("to_test_core", AffinitySwitchFnTy);
  FunctionCallee ToManagementCoreFn =
    M.getOrInsertFunction("to_management_core", AffinitySwitchFnTy);

  /*
  //Make sure the main symbol is in the dynsym table
  //TODO doesnt work, use -Wl,--export-dynamic-symbol=main instead
  FunctionCallee MainFn = M.getFunction("main");
  if (MainFn) {
    Function* Main = dyn_cast<Function>(MainFn.getCallee());
    Main->setLinkage(GlobalValue::ExternalLinkage);
    Main->setVisibility(GlobalValue::DefaultVisibility);
    IRBuilder<> IRB(&*Main->begin()->begin());
  }
  */

  //Add affinity switches around calls to external code
  //Switching affinity will incur large overhead due to data cache inefficiencies (coherence, snooping, etc)
  //TODO merge neighboring external calls
  unsigned inlineAsmCalls = 0;
  unsigned indirectCalls = 0;
  unsigned AffinitySwitches = 0;
  std::string brol;
  for (Function& F: M) {
    for (BasicBlock& BB: F) {
      for (auto I = BB.begin(); I != BB.end(); I++) {
        if (CallInst* CI = dyn_cast<CallInst>(I)) {
          //outs() << *CI << "\n";
          if (CI->isInlineAsm()) { //Does it "call" into asm (in LLVM, inline asm can only get accessed through calls)
            errs() << "\"Call\" to inline asm: " << *CI << "\n";
            //Check if the "callee" (inline asm) makes external calls
            auto asmm = dyn_cast<InlineAsm>(CI->getCalledOperand());
            assert(asmm);
            std::string asm_code = asmm->getAsmString();
            auto loc = asm_code.find("call"); //x86 specific
            if (loc != asm_code.npos) {
              errs() << "Call detected inside inline asm! " << asm_code << "\n";
              errs() << "We do not know if it calls an external function. Press any key to continue\n";
              std::getline(std::cin, brol);
              inlineAsmCalls++;
            }
          } else if (CI->isIndirectCall()) {
            //Can we assume external code is usually not indirectly called?
            //TODO do small DFA to find out?
            errs() << *CI->getFunction() << "\n";
            errs() << "Indirect call: " << *CI << "\n";
            errs() << "We do not know if it calls an external function\n";
            errs() << "Insert an affinity switch [Y/n]?\n";
            std::getline(std::cin, brol);
            if (brol != "n") {
              errs() << "Inserting affinity switch\n";
              assert(!CI->isTailCall());
              CallInst::Create(ToManagementCoreFn, {}, "", CI);
              CallInst::Create(ToTestCoreFn, {}, "", ++I);
              I--;
              AffinitySwitches++;
            }
            indirectCalls++;
          } else {
            Function* callee = CI->getCalledFunction();
            assert(callee);
            if (/*!callee->isIntrinsic() &&*/ callee->isDeclaration()) { //LLVM intrinics can get compiled to libc functions, so conservatively switch affinity
              //errs() << "Call to external code: " << *CI << "\n";
              //We moved the affinity switch code into seperate functions to
              //reduce the amount of code in the program (less code to cache)
              assert(!CI->isTailCall());
              CallInst::Create(ToManagementCoreFn, {}, "", CI);
              CallInst::Create(ToTestCoreFn, {}, "", ++I);
              I--;
              AffinitySwitches++;
            }
          }
        }
      }
    }
  }

  errs() << "Inserted " << AffinitySwitches << " affinity switches\n";
  if (indirectCalls) errs() << llvm::raw_fd_ostream::Colors::YELLOW;
  if (inlineAsmCalls) errs() << llvm::raw_fd_ostream::Colors::RED;
  errs() << "Warning: " << indirectCalls << " indirect calls and " << inlineAsmCalls << " calls in inline assembly!\n";
  errs() << llvm::raw_fd_ostream::Colors::RESET;

  /*
  std::error_code EC;
  auto F = raw_fd_ostream(StringRef((M.getName() + ".out").str()), EC);
  M.print(F, nullptr);
  */
}

struct AffinityPass : PassInfoMixin<AffinityPass> {
  PreservedAnalyses run(Module &M, ModuleAnalysisManager &) {
    instrumentModule(M);
    return PreservedAnalyses::none();
  }
};

//Pass registration in new PM to be used by clang
extern "C" LLVM_ATTRIBUTE_WEAK
::llvm::PassPluginLibraryInfo llvmGetPassPluginInfo() {
  return {
    LLVM_PLUGIN_API_VERSION, "AffinityPass", LLVM_VERSION_STRING,
      [](PassBuilder &PB) {
        PB.registerFullLinkTimeOptimizationLastEPCallback(
        //PB.registerOptimizerLastEPCallback(
          [](ModulePassManager &MPM, OptimizationLevel O) {
            MPM.addPass(AffinityPass());
        });
      }
  };
}

  /*
  Constant* TestCore = ConstantInt::get(Int32Ty, 2);
  Constant* ManagementCore = ConstantInt::get(Int32Ty, 3);

  //sched_setaffinity
  FunctionType* SetAffinityFnTy =
    FunctionType::get(Int32Ty, {Int32Ty, Int64Ty, PtrTy}, false);
  FunctionCallee SchedSetAffinityFn =
    M.getOrInsertFunction("sched_setaffinity", SetAffinityFnTy);

  //cpu_set_t
  ArrayType* CPUSetTy = ArrayType::get(Int64Ty, 16);
  assert(CPUSetTy);
  DataLayout DL = M.getDataLayout();
  assert(CPUSetTy->isSized());
  Constant* CPUSetSize =
    ConstantInt::get(Int64Ty, DL.getTypeSizeInBits(CPUSetTy));

  Constant* TestCoreMask = M.getOrInsertGlobal("TEST_CORE_MASK", CPUSetTy);
  Constant* ManagementCoreMask =
    M.getOrInsertGlobal("MANAGEMENT_CORE_MASK", CPUSetTy);

              CallInst* affinityCallIn = CallInst::Create(SchedSetAffinityFn,
                {Zero32, CPUSetSize, TestCoreMask}, "", CI);
              CallInst* affinityCallOut = CallInst::Create(SchedSetAffinityFn,
                {Zero32, CPUSetSize, ManagementCoreMask}, "", ++I);
  */
  /*
  //Define CPU mask globals
  Constant* ZeroCPUSet = ConstantAggregateZero::get(CPUSetTy);
  GlobalVariable* TestCoreMask = new GlobalVariable(CPUSetTy, false,
    GlobalValue::LinkageTypes::InternalLinkage, ZeroCPUSet, "TEST_CORE_MASK");
  M.insertGlobalVariable(TestCoreMask);
  GlobalVariable* ManagementCoreMask = new GlobalVariable(CPUSetTy, false,
    GlobalValue::LinkageTypes::InternalLinkage, ZeroCPUSet,
    "MANAGEMENT_CORE_MASK");
  M.insertGlobalVariable(ManagementCoreMask);
  */

    /*
    FunctionType* InitCPUSetsTy = FunctionType::get(VoidTy, {});
    FunctionCallee InitCPUSetsFn =
      M.getOrInsertFunction("init_dienen_brol", InitCPUSetsTy);
    IRB.CreateCall(InitCPUSetsFn, {}); //call the init beforehand
    */

    /* Init masks in pass
    //CPU_ZERO
    FunctionType* CPUZeroFnTy =
      FunctionType::get(VoidTy, {Int64Ty, PtrTy}, false);
    FunctionCallee CPUZeroFn =
      M.getOrInsertFunction("CPU_ZERO", CPUZeroFnTy);

    //CPU_SET
    FunctionType* CPUSetFnTy =
      FunctionType::get(VoidTy, {Int32Ty, Int64Ty, PtrTy}, false);
    FunctionCallee CPUSetFn = M.getOrInsertFunction("CPU_SET", CPUSetFnTy);

    //Setup CPU masks
    IRB.CreateCall(CPUZeroFn, {CPUSetSize, TestCoreMask});
    IRB.CreateCall(CPUSetFn, {TestCore, CPUSetSize, TestCoreMask});
    IRB.CreateCall(CPUZeroFn, {ManagementCoreMask});
    IRB.CreateCall(CPUSetFn, {ManagementCore, ManagementCoreMask});
    */
