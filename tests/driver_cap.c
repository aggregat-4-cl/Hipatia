#include <stdio.h>
long sum_ptr(const long *p, unsigned long n) { long s=0; for(unsigned long i=0;i<n;i++) s+=p[i]; return s; }
long ffi_ok(unsigned long off, unsigned long len);
int main(void){ printf("%ld\n", ffi_ok(1,2)); return 0; }
