//! verdict: javac 27.0.1.1 reject h=e0a3c6ee6caccfb2 compiler.err.initializer.must.be.able.to.complete.normally@2:23
class C { static E e; static { throw e; } } class E extends RuntimeException {}
                   // ^^^^^^^^^^^^^^^^^^^ J20002 always-throws
