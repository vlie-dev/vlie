//! verdict: javac 25.0.5 reject h=9bcced299f73f583 compiler.err.native.meth.cant.have.body@2:25
class Baz { native void process(int x) { System.out.println(x); } }
         // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J02007 native-method-with-body
