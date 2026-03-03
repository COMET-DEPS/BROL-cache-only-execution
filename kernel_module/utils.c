


/*
#include "module.h"

//Space is not included in parsing
//Arg:start is advanced to the char after space
//Beware! sizeof(unsigned long) == sizeof(void*)
static int parse_ul(char** start, char* end, phys_addr_t* ret) {
  *end = '\0'; //replaces space

  int r;
  if (sizeof(phys_addr_t) == 32) {
    r = kstrtoul(*start, 0, (unsigned long*)ret); //auto-detect base
  } else {
    r = kstrtoull(*start, 0, ret); //auto-detect base
  }
  if (r) { //auto-detect base
    ERR("Failed to convert to unsigned long\n");
    return -1;
  } else {
    INFO("Converted to %pa\n", ret);
  }

  //Advance buffer
  *start = end + 1;

  return 0;
}

//Return 0 on error
//proc file format: "N\ndata0 data1 ... dataN-1 "
//Note the terminating space!
//Allocates buffer and returns ownership in arg:out
//Base is auto-detected based on prefix
unsigned long parse_phys_ptr_args(
  const char* __user buffer, size_t count, phys_addr_t** out
) {
  char* input_buffer = NULL;
  unsigned long ret = 0;
  if (*out != NULL) {
    ERR("Bug");
    ret = 0;
    goto out;
  }
  input_buffer = kmalloc(count + 1, GFP_KERNEL);
  if (!input_buffer) {ret = 0; goto out;}

  if (copy_from_user(input_buffer, buffer, count)) {
    ERR("Failed to copy from user\n");
    ret = 0;
    goto out;
  }

  char* input_end = &input_buffer[count];
  *input_end = 0x00; //for the string functions

  char* next_input = input_buffer;
  char* nl = strchr(next_input, '\n');
  if (!nl) {ret = 0; goto out;}
  unsigned long len = 0;
  if (parse_ul(&next_input, nl, (phys_addr_t*)&len)) {ret = 0; goto out;} //TODO
  *out = kmalloc_array(len, sizeof(phys_addr_t), GFP_KERNEL);
  if (!*out) {ret = 0; goto out;}

  unsigned long idx = 0;
  while (next_input < input_end) {
    char* space = strchr(next_input, ' ');
    if (!space) {ret = 0; goto out;}
    phys_addr_t addr = 0;
    if (parse_ul(&next_input, space, &addr)) {ret = 0; goto out;}
    if (idx >= len) {
      ERR("Given length (%lu) smaller than actual length\n", len);
      ret = 0;
      goto out;
    }
    (*out)[idx++] = addr;
  }

  if (idx != len) {
    ERR("Given length (%lu) does not match actual length (%lu)\n", len, idx);
    ret = 0;
    goto out;
  }

  ret = len;

out:
  if (input_buffer) kfree(input_buffer);
  return ret;
}
*/
