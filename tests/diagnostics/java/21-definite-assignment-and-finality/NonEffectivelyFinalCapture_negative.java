//! tests: J21007 blank-local-assigned-once
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ab076d50cbc85552
class T { void f() { int n; n = 1; Runnable r = () -> System.out.println(n); } }
