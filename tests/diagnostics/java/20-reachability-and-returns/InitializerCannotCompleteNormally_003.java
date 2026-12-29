//! verdict: javac 27.0.1.1 reject h=f31c88e29b058876 compiler.err.initializer.must.be.able.to.complete.normally@2:27
class C { E e; boolean b; { if (b) throw e; else throw e; } } class E extends RuntimeException {}
                       // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J20002 if-else-both-throw
