//! verdict: javac 25.0.5 reject h=032b57211f329831 compiler.err.abstract.meth.cant.have.body@2:36
abstract class Baz { abstract void process(int x) { System.out.println(x); } }
                  // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J02006 abstract-method-with-body
