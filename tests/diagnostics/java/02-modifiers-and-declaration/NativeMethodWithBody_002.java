//! verdict: javac 25.0.5 reject h=c7b20e8f236b2b8f compiler.err.native.meth.cant.have.body@2:24
class Bar { native int getValue() { return 0; } }
         // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J02007 native-method-with-body
