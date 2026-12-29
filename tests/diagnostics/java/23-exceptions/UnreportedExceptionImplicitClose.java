//! verdict: javac 27.0.1.1 reject h=163eb187be93a6e3 compiler.err.unreported.exception.implicit.close@4:31
class Ex extends java.lang.Exception {}
class Res implements java.lang.AutoCloseable { public void close() throws Ex {} }
class A { void f() { try (Res r = new Res()) {} } }
                           // ^^^^^^^^^^^^^ J23005 close-throws-checked
