//! tests: J08002 constant-in-range
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f66563d4b0c860a8
class T { void f() { byte b = 100; byte e = -128; char c = 65; short s = 32767; } }
