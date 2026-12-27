//! expect: none
//! verdict: javac 25.0.5 accept h=94018fd6d4e4f40b
class A { interface X { void f(int[] x); } X a = (int x[]) -> { }; }
