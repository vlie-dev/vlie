//! verdict: javac 27.0.1.1 reject h=6baea6b29ca59a11 compiler.err.cant.inherit.diff.arg@2:28 compiler.err.repeated.interface@2:77
interface Comparable<T> {} class C implements Comparable<String>, Comparable<Integer> {} class String {} class Integer {}
                        // ^^^^^^^ J13002 direct-different-arguments
//~^^ J13003 different-parameterizations-repeat
