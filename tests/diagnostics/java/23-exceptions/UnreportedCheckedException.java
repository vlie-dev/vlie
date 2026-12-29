//! verdict: javac 27.0.1.1 reject h=7828e56ca20e67b6 compiler.err.unreported.exception.need.to.catch.or.throw@3:45
class Ex extends java.lang.Exception {}
class A { void g() throws Ex {} void f() { g(); } }
                                        // ^^^ J23001 call-to-throwing-method
