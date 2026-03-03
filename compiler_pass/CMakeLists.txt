cmake_minimum_required(VERSION 3.20)
project(affinity-pass)

set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

find_package(LLVM 19.1.7 REQUIRED CONFIG)
message(STATUS "Found LLVM ${LLVM_PACKAGE_VERSION}")
message(STATUS "Using LLVMConfig.cmake in: ${LLVM_DIR}")
message(STATUS "Using include dirs: ${LLVM_INCLUDE_DIRS}")

# Use the same C++ standard as LLVM does
set(CMAKE_CXX_STANDARD 17 CACHE STRING "")

# LLVM is normally built without RTTI. Be consistent with that.
if(NOT LLVM_ENABLE_RTTI)
  set(CMAKE_CXX_FLAGS "${CMAKE_CXX_FLAGS} -fno-rtti")
endif()


add_library(AffinityPass SHARED pass.cpp)
include_directories(AffinityPass ${LLVM_INCLUDE_DIRS})
#target_link_libraries(AffinityPass LLVM)
