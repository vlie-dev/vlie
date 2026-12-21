//! verdict: javac 25.0.5 reject h=90e0839cfc872a69 compiler.err.expected@2:46
class Foo { void bar() { int[] a = new int[10; } }
                                          // ^ J01003 array-creation-dimension
