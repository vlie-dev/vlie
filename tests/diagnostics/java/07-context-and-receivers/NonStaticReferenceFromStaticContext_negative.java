//! tests: J07001 explicit-instance-receiver
//! expect: none
//! verdict: javac 27.0.1.1 accept h=41596fed51673c5f
class A { int n; void m() {} static int f() { return new A().n; } static void g() { new A().m(); } }
