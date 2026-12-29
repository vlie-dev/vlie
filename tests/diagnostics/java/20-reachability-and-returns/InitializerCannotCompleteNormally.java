//! verdict: javac 27.0.1.1 reject h=33bbaf4e79f691ce compiler.err.initializer.must.be.able.to.complete.normally@2:11
class C { { while (true) {} } }
       // ^^^^^^^^^^^^^^^^^^^ J20002 infinite-loop
