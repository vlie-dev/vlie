//! verdict: javac 25.0.5 reject h=8db69d0884e551eb compiler.err.cant.inherit.diff.arg@2:43 compiler.err.repeated.interface@2:73
interface Box<T> {} class A {} class B {} class D implements Box<A>, Box<B> {}
                                       // ^^^^^^^ J13002 direct-different-arguments
//~^^ J13003 different-parameterizations-repeat
