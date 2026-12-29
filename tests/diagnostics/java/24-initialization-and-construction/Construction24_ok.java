//! tests: J24001 backward-reference
//! tests: J24002 read-after-super
//! tests: J24003 assignment-after-super
//! tests: J24004 delegation-without-cycle
//! tests: J24005 enum-constructor-without-super
//! expect: none
//! verdict: javac 27.0.1.1 accept h=714d780904911772
class A {
  int x = 1; int y = x;
  int n = 1;
  A() { super(); this.n = 2; int k = n; }
  A(int z) { this(); }
}
enum E { A; E() {} }
