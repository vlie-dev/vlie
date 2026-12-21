//! verdict: javac 25.0.5 reject h=bdb9c8fddf99719d compiler.err.missing.meth.body.or.decl.abstract@2:17 compiler.err.missing.meth.body.or.decl.abstract@2:36
class Foo { int getValue(); String getName(); }
                       // ^ J02016 concrete-method-without-body
                                         // ^ J02016 concrete-method-without-body
