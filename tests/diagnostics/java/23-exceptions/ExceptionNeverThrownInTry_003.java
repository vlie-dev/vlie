//! verdict: javac 25.0.5 reject h=8af18047e4c11721 compiler.err.except.never.thrown.in.try@4:49
class Ex extends java.lang.Exception {}
class Ex2 extends Ex {}
class A { void ok() {} void f() { try { ok(); } catch (Ex2 e) {} } }
//~^ J23003 nothing-thrown
