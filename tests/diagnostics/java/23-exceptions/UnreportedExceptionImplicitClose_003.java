//! verdict: javac 25.0.5 reject h=01ca68e0527ec76e compiler.err.unreported.exception.implicit.close@4:31
class Ex extends java.lang.Exception {}
class Res implements java.lang.AutoCloseable { public void close() throws Ex {} }
class A { void g() { try (Res r = new Res()) { int x = 1; } } }
                           // ^^^^^^^^^^^^^ J23005 close-throws-checked
