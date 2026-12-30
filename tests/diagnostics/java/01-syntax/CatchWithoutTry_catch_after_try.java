//! tests: J01069 catch-after-try
//! expect: none
//! verdict: javac 27.0.1.1 accept h=48dd70654cdecb83
class Near { void f() { try {} catch (RuntimeException e) {} } }
