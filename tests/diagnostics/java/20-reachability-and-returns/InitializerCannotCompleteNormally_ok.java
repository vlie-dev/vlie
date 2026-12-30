//! tests: J20002 non-constant-loop-condition
//! tests: J20002 if-without-else-throws
//! expect: none
//! verdict: javac 27.0.1.1 accept h=44a78dd2af6754da
class E extends RuntimeException {} class C {
  int x;
  { x = 1; }
  static { for (int i = 0; i < 3; i = i + 1) {} }
  E e; boolean b;
  { if (b) throw e; }
  { while (b) {} }
}
