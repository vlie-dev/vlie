//! verdict: javac 27.0.1.1 reject h=d8ad5689fa31c737 compiler.err.unreported.exception.need.to.catch.or.throw@3:22
class Ex extends java.lang.Exception {}
class A { void f() { throw new Ex(); } }
                  // ^^^^^^^^^^^^^^^ J23001 throw-of-checked-type
