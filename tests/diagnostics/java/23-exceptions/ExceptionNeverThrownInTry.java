//! verdict: javac 25.0.5 reject h=bcee73a26afc167b compiler.err.except.never.thrown.in.try@3:49
class Ex extends java.lang.Exception {}
class A { void ok() {} void f() { try { ok(); } catch (Ex e) {} } }
//~^ J23003 nothing-thrown
