//! tests: J00014 underscore-inside-fraction-and-exponent
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cc96a3eddf124b4f
class A {
    double fraction = .5_5e1_0;
    double hex = 0x1_0.8_8p1_0;
}
