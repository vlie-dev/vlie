//! verdict: javac 27.0.1.1 reject h=45b53b2478e20833 compiler.err.unreported.exception.implicit.close@5:54
class Ex extends java.lang.Exception {}
class Plain implements java.lang.AutoCloseable { public void close() {} }
class Res implements java.lang.AutoCloseable { public void close() throws Ex {} }
class A { void f() { try (Plain p = new Plain(); Res r = new Res()) {} } }
                                                  // ^^^^^^^^^^^^^ J23005 second-resource-close-throws
