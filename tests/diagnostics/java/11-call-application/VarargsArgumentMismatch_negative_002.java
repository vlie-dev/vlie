//! tests: J11004 array-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=58e49b9a25cbdac7
class A {
  static int sum(int... xs) { return 0; }
  int m() { return sum(new int[] {1, 2}); }
}
