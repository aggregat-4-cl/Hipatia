#include <stdio.h>
#include <stdint.h>
unsigned int cpu_cache_line(void);
uint64_t spec_weights(void);
double test_slice(void);
double sum_slice(const float *p, unsigned long n) {
    double s = 0.0;
    for (unsigned long i = 0; i < n; i++) s += (double)p[i];
    return s;
}
int main(void) {
    printf("cache_line=%u weights=%llu slice=%.2f\n",
        cpu_cache_line(), (unsigned long long)spec_weights(), test_slice());
    return 0;
}
