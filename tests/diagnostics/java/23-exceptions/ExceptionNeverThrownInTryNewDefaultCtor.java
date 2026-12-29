//! verdict: javac 27.0.1.1 reject h=68c5e382d43b1b40 compiler.err.except.never.thrown.in.try@4:39
class Ex extends java.lang.Exception {}
class R {}
class A { void f() { try { new R(); } catch (Ex e) {} } }
//~^ J23003 new-with-default-constructor
