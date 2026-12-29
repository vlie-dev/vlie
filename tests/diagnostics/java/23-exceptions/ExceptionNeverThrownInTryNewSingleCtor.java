//! verdict: javac 27.0.1.1 reject h=e0bd82051f6749c4 compiler.err.except.never.thrown.in.try@4:39
class Ex extends java.lang.Exception {}
class R { R() {} }
class A { void f() { try { new R(); } catch (Ex e) {} } }
//~^ J23003 new-with-non-throwing-constructor
