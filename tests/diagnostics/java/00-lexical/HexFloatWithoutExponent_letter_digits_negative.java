//! tests: J00021 hex-fraction-with-letter-digits
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e51ad94a1549d230
class A {
    double f = 0x1.5fp1;
    double d = 0x1.5dp1;
    double noWhole = 0x.8p1;
    float suffix = 0x1.5fp1f;
}
