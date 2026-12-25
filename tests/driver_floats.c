#include <stdio.h>
double addf64(double,double);
float mulf32(float,float);
double poly64(double);
double mix(double,float);
float negf(float);
long gt(double,double);
float f32lit(float);
int main(void){
  printf("%.2f %.2f %.2f %.2f %.2f %ld %.2f\n",
    addf64(1.25,2.5), (double)mulf32(1.5f,2.0f), poly64(2.0),
    mix(1.5,2.5f), (double)negf(3.25f), gt(4.0,2.0), (double)f32lit(1.0f));
  return 0;
}
