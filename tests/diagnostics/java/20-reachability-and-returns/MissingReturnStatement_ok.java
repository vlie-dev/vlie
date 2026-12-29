//! tests: J20003 ends-in-infinite-loop
//! tests: J20003 ends-in-throw
//! tests: J20003 if-else-both-return
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f23fb93113a24556
class T {
  int a() { while (true) {} }
  int b(boolean x) { if (x) return 1; else return 2; }
  int c() { throw new RuntimeException(); }
  void d() {}
  T() {}
  int e(int s) { return switch (s) { case 1 -> 10; default -> 0; }; }
}
