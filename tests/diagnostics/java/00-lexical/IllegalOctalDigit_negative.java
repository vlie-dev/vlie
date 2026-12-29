//! tests: J00016 leading-zero-floating-point
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8d3cc9669d43ad15
class A { float a = 090f; double b = 08.5; double c = 09e1; }
