//! tests: J11004 matching-elements
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b77efcc75f3fa1fd
class A {
  static int sum(int... xs) { return 0; }
  int m() { return sum(1, 2, 3); }
}
