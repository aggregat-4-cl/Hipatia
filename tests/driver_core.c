#include <stdio.h>
#include <stdint.h>
struct Vec2 { float x; double y; };
long fact(long);
double cvt(long);
long f32cmp(float,float);
double neg_lit(void);
long call_for_slice(void);
double choose(long);
double use_vec(void);
long nested(long);
long add3(long,long,long);
double sub_ret(double);
int main(void) {
    printf("fact=%ld cvt=%.2f cmp(1,2)=%ld cmp(2,2)=%ld cmp(3,2)=%ld neg=%.2f\n",
        fact(6), cvt(3), f32cmp(1.0f,2.0f), f32cmp(2.0f,2.0f), f32cmp(3.0f,2.0f), neg_lit());
    printf("for_slice=%ld choose=%0.2f,%.2f vec=%.2f nested=%ld add3=%ld abs=%.2f,%.2f\n",
        call_for_slice(), choose(1), choose(0), use_vec(), nested(4), add3(1,2,3), sub_ret(-3.5), sub_ret(2.5));
    return 0;
}
