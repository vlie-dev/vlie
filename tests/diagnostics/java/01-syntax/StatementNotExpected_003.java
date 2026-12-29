//! verdict: javac 27.0.1.1 reject h=31a9f37929ee1799 compiler.err.class.not.allowed@2:45
class T { void f(int[] a) { for (int x : a) enum E { A } } }
                                         // ^^^^^^^^^^^^ J01075 enum-as-for-each-body
