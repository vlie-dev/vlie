//! verdict: javac 27.0.1.1 reject h=ef4b9071f5d1b6f3 compiler.err.except.never.thrown.in.try@4:73
class Ex extends java.lang.Exception {}
class Other extends java.lang.Exception {}
class A { void o() throws Other {} void f() throws Other { try { o(); } catch (Ex e) {} } }
//~^ J23003 unrelated-checked-thrown
