//! tests: J23003 catch-of-exception
//! expect: none
//! verdict: javac 27.0.1.1 accept h=56bf028d20f28d2a
class T { void f() { try { } catch (Exception e) {} } }
