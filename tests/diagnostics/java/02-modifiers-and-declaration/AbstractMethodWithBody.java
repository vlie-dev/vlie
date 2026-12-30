//! verdict: javac 27.0.1.1 reject h=763f1a495528c70f compiler.err.abstract.meth.cant.have.body@2:36
abstract class Foo { abstract void foo() { } }
                  // ^^^^^^^^^^^^^^^^^^^^^^^ J02006 abstract-method-with-body
