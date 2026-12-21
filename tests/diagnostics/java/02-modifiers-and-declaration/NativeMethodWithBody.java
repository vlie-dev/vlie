//! verdict: javac 25.0.5 reject h=5133a3d587b2f8cc compiler.err.native.meth.cant.have.body@2:25
class Foo { native void foo() { } }
         // ^^^^^^^^^^^^^^^^^^^^^ J02007 native-method-with-body
