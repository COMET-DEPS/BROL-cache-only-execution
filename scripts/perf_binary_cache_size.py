#!/usr/bin/env python3
import re
import sys
import os
import subprocess

# This script collects all instructions in an execution trace of a program
# invocation
# Every code location is only counted once
# The result shows which instructions need to be present in the cache to have
# a successfull cache-only execution of the same program invocation
# It prints all collected instruction and the total storage size to stdout

# USAGE: ./perf_binary_cache_size.py <program> <program_args>

def parse_file(command_path, stdout):

    pattern = re.compile(
        r"^\s*(?P<name>\S+)\s+" \
        r"(?P<pid>\d+)\s+" \
        r"(?P<cpu>\[\d+\])\s+" \
        r"(?P<timestamp>[0-9.]+):\s+" \
        r"(?P<addr>[0-9a-f]+)\s+" \
        r"(?P<func>(?:\S*<[\S ]+>\S+)?(?:\S+)?)\s+" \
        r"\((?P<path>\S+)\)\s+insn:\s+" \
        r"(?P<insn>.+)$"
    )
    collecting = True
    unique_insn_list = []
    dist = 0
    touched_addrs = set()
    started = False
    last = ""

    for line_number, line in enumerate(stdout.splitlines(), start=1):
        line = line.strip()

        match = pattern.match(line)
        if not match:
            print(f"Warning: Line {line_number} did not match expected format.")
            exit()
            #continue

        groups = match.groupdict()
        loc = groups["func"]
        func = loc.split('+')[0]
        path = groups["path"]
        insn = groups["insn"]
        addr = groups["addr"]

        # Skip everything before main
        # There should be no calls to the to_management/test_core fns before main
        if not started and func != "main":
            continue
        else:
            started = True

        if collecting and func == "to_management_core":
            collecting = False
            dist = 0
        elif not collecting and func == "to_test_core":
            collecting = True
            if dist > 18: # only the call (and its arg setup) instructions should exec on test core
                # Note: indirect calls to internal code are conservatively surrounded by affinity switches but they can inflate the dist value
                print("distance between to_management_core and to_test_core was " + str(dist) + " (to_managenent_core call at " + last + ")")
                exit()

        if collecting and path == command_path:
            last = loc #for debugging
        # If we are in collection mode, collect the insn if it is part of the traced program
        if collecting and path == command_path and addr not in touched_addrs:
            unique_insn_list.append(insn.split())
            touched_addrs.add(addr)
        # Count the number of instructions between to_management_core and to_test_core
        if not collecting and path == command_path:
            dist += 1

    if not collecting:
        print("Trace did not end on test core!") #is possible when program exits by calling libc::exit
        exit()

    return unique_insn_list

def main():
    if len(sys.argv) < 2:
        print("Usage: {} <command_path> <command_args>".format(sys.argv[0]))
        sys.exit(1)

    command_path = os.path.abspath(sys.argv[1])
    command_args = sys.argv[2:]

    if subprocess.run(["perf", "record", "-e", "intel_pt//u", "--", command_path] + command_args, capture_output=False, text=True).returncode != 0:
        exit()
        #pass

    result = subprocess.run(["perf", "script", "--insn-trace"], capture_output=True, text=True)
    if result.returncode != 0:
        exit()

    inst_list = parse_file(command_path, result.stdout)

    total = 0
    print("Collected insn fields:")
    for insn in inst_list:
        print(insn)
        total += len(insn)
    print("total " + str(total/1024) + " KiB")

if __name__ == "__main__":
    main()
