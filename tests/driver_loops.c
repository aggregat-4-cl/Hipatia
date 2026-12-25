#include <stdio.h>
long sum_to(long);
long sum_arr(void);
long sum_for(void);
long ptr_sum(const long*, unsigned long);
int main(void) {
    long a[3] = {5,6,7};
    printf("%ld %ld %ld %ld\n", sum_to(10), sum_arr(), sum_for(), ptr_sum(a,3));
    return 0;
}
