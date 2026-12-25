#include <stdio.h>
#include <stdint.h>
double sum_f32_slice(const float *p, unsigned long n) { double s=0; for(unsigned long i=0;i<n;i++) s+=p[i]; return s; }
double call_slice_sum(void);
long write_i64(long *p, long v);
int point_sum(void);
struct Mixed { unsigned char tag; unsigned long value; unsigned int tail; };
unsigned long mixed_check(const struct Mixed *p);
int main(void) {
    long x = 0;
    long w = write_i64(&x, 42);
    struct Mixed m = { 5, 1000, 0 };
    printf("%.2f %ld %ld %d %lu\n", call_slice_sum(), x, w, point_sum(), mixed_check(&m));
    return 0;
}
