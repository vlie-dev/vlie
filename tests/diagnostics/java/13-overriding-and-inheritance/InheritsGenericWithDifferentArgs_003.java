//! verdict: javac 25.0.5 reject h=318c8b3b208ea8fa compiler.err.cant.inherit.diff.arg@2:46 compiler.err.repeated.interface@2:82
interface Holder<T> {} class X {} class Y {} class Z implements Holder<X>, Holder<Y> {}
                                          // ^^^^^^^ J13002 direct-different-arguments
//~^^ J13003 different-parameterizations-repeat
