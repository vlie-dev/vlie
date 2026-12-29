//! verdict: javac 27.0.1.1 reject h=b65369d59b2cffd0 compiler.err.unreported.exception.need.to.catch.or.throw@4:76
class Ex extends java.lang.Exception {}
class Other extends java.lang.Exception {}
class A { void g() throws Ex {} void h() throws Other {} void f() { try { g(); h(); } catch (Other o) {} } }
                                                                       // ^^^ J23001 catch-of-other-type
