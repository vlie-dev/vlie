//! verdict: javac 25.0.5 reject h=b5739366ce799f04 compiler.err.abstract.meth.cant.have.body@2:35
abstract class Bar { abstract int getValue() { return 0; } }
                  // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J02006 abstract-method-with-body
