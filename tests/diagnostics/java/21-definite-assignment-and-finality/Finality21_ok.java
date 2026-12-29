//! tests: J21003 loop-local-final
//! tests: J21004 constructor-assigns-field
//! tests: J21006 blank-final-assigned-once
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9bd196f03e5a801a
class C {
  final int a = 1;
  static final int b = 2;
  final int c;
  C() { c = 3; }
}
class D { void f() { final int x; x = 1; } void g(int n) { for (int i = 0; i < n; i = i + 1) { final int y = i; } } }
