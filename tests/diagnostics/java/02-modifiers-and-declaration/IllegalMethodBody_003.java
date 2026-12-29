//! verdict: javac 27.0.1.1 reject h=10aad761f33d85cc compiler.err.missing.meth.body.or.decl.abstract@2:27
abstract class Foo { void bar(); }
                            // ^ J02016 concrete-method-in-abstract-class
