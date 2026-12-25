#include <stdio.h>
#include <stdint.h>
typedef struct { int32_t x, y; } Point;
typedef struct { int32_t a, b, c; } Triple;
typedef struct { int64_t a, b; } Quad;
typedef struct { int64_t a, b, c; } Big;
typedef struct { float a, b; } F2;
typedef struct { float a, b, c; } F3;
typedef struct { float a; double b; } DF;
typedef struct { double a; int64_t b; } MixedD;
typedef struct { int32_t a; int32_t b; double c; } MixedE;
typedef struct { float a; int32_t b; } Merged;
typedef struct { double a, b, c; } BigF;
typedef struct { Point p; float z; float w; } Inner;
typedef struct { float v[3]; } WithArray;
typedef struct { const long *p; unsigned long n; } Slice;

long sum8(long,long,long,long,long,long,long,long);
double sum9f(double,double,double,double,double,double,double,double,double);
double mix_scalar(long,double,long,double,long,double,long,double,long,double);
long point_call(void); Point make_point(int,int);
long big_call(void); Big make_big(long,long,long);
double mixedd_call(void); MixedD make_mixedd(double,long);
double inner_call(void); Inner make_inner(void);
long quad_call(void); Quad make_quad(long,long);
double bigf_call(void); BigF make_bigf(double,double,double);
long slice_call(void);
int triple_call(void); Triple make_triple(int,int,int);
float f3_call(void); F3 make_f3(float,float,float);
double df_call(void); int merged_call(void);
float array_struct_sum(WithArray); WithArray make_array_struct(void);
long c_call_all(void); double c_call_allf(void);
int c_take_point(Point); long c_take_big(Big); double c_take_mixedd(MixedD);
Slice pass_slice(Slice);
double many_mixed(long,double,long,double,long,double,long,double,long,double,long,double,long,double,long,double,double);
double c_many_mixed_call(void);
BigF sret_mixed(long,double,BigF,long,long,long,long,long);

long c_sum8(long a,long b,long c,long d,long e,long f,long g,long h){ return a+2*b+3*c+4*d+5*e+6*f+7*g+8*h; }
double c_sum9f(double a,double b,double c,double d,double e,double f,double g,double h,double i){ return a+2*b+3*c+4*d+5*e+6*f+7*g+8*h+9*i; }
void c_void(long x){ (void)x; }
Point c_make_point(int x,int y){ Point p={x,y}; return p; }
Big c_make_big(long a,long b,long c){ Big v={a,b,c}; return v; }
long c_big_sum(Big v){ return v.a + v.b*2 + v.c*3; }
MixedD c_mixedd_make(double a,long b){ MixedD v={a,b}; return v; }
double c_mixedd_sum(MixedD v){ return v.a + (double)v.b; }
Inner c_make_inner(void){ Inner i={{1,2},0.5f,0.25f}; return i; }
double c_inner_sum(Inner v){ return v.p.x + v.p.y + (double)v.z + (double)v.w; }
long c_quad2(long a,long b,Quad q){ return a*1000 + b*100 + q.a + q.b; }
BigF c_make_bigf(double a,double b,double c){ BigF v={a,b,c}; return v; }
double c_take_bigf(BigF v){ return v.a + v.b + v.c; }
long c_sum_slice(long a,long b,long c,long d,long e,long f,const long *s,unsigned long n){ return a+b+c+d+e+f+s[0]*10+s[1]*100+n; }
Triple c_make_triple(int a,int b,int c){ Triple t={a,b,c}; return t; }
int c_triple(Triple t){ return t.a*100 + t.b*10 + t.c; }
F3 c_make_f3(float a,float b,float c){ F3 v={a,b,c}; return v; }
float c_f3(F3 v){ return v.a + v.b*10.0f + v.c*100.0f; }
DF c_make_df(float a,double b){ DF v={a,b}; return v; }
double c_df(DF v){ return v.a + v.b; }
Merged c_make_merged(float a,int b){ Merged v={a,b}; return v; }
int c_merged(Merged v){ return (int)v.a*100 + v.b; }

Slice pass_slice(Slice s){ return s; }
double c_many_mixed(long a,double b,long c,double d,long e,double f,long g,double h,long i,double j,long k,double l,long m,double n,long o,double p,double q){
    return (double)(a+c+e+g+i+k+m+o) + (b+d+f+h+j+l+n+p+q);
}
int main(void){
    printf("sum8=%ld sum9f=%.1f mix=%.1f\n", sum8(1,2,3,4,5,6,7,8), sum9f(1,2,3,4,5,6,7,8,9), mix_scalar(1,2.0,3,4.0,5,6.0,7,8.0,9,10.0));
    Point p = make_point(6,7); Big b = make_big(1,2,3); MixedD md = make_mixedd(1.5,4); Quad q = make_quad(5,6);
    BigF bf = make_bigf(1,2,3); Triple t = make_triple(7,8,9); F3 f3 = make_f3(1,2,3);
    Inner in = make_inner(); WithArray wa = make_array_struct();
    printf("pt=%d,%d big=%ld,%ld,%ld md=%.1f,%ld quad=%ld,%ld bf=%.1f,%.1f,%.1f\n",
        p.x,p.y,b.a,b.b,b.c,md.a,(long)md.b,q.a,q.b,bf.a,bf.b,bf.c);
    printf("triple=%d,%d,%d f3=%.1f,%.1f,%.1f inner=%d,%d,%.2f,%.2f array=%.2f,%.2f,%.2f\n",
        t.a,t.b,t.c,f3.a,f3.b,f3.c,in.p.x,in.p.y,in.z,in.w,wa.v[0],wa.v[1],wa.v[2]);
    printf("calls: %ld %.1f %ld %ld %.1f %.1f %ld %.1f %ld %ld %.1f %.1f %.1f %ld %.1f %ld %ld %.1f\n",
        c_call_all(), c_call_allf(), point_call(), big_call(), mixedd_call(), inner_call(), quad_call(), bigf_call(),
        slice_call(), (long)triple_call(), (double)f3_call(), df_call(), (double)array_struct_sum(wa),
        (long)c_take_point(p), c_take_mixedd(md), (long)merged_call(), c_take_big(b), c_take_bigf(bf));
    long arr[3] = {7, 8, 9};
    Slice sin = { arr, 3 };
    Slice sout = pass_slice(sin);
    printf("pass_slice: p_ok=%d n=%lu sum=%ld\n", sout.p == arr, sout.n, sout.p[0] + sout.p[1] + sout.p[2]);
    printf("many_mixed=%.1f c_many=%.1f\n", many_mixed(1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17), c_many_mixed_call());
    BigF sm = sret_mixed(1, 0.5, bf, 2, 3, 4, 5, 6);
    printf("sret_mixed=%.1f,%.1f,%.1f\n", sm.a, sm.b, sm.c);
    return 0;
}
