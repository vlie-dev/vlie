//! verdict: javac 27.0.1.1 reject h=b04bf58a03890da2 compiler.err.expected@2:32
class Foo { int[] x = new int[5; }
                            // ^ J01003 array-creation-dimension
