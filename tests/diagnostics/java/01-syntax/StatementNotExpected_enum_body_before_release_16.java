//! tests: J01075 enum-body-before-release-16
//! release: 11
//! verdict: javac 27.0.1.1 reject h=e34433fabcedadf2 compiler.err.local.enum@4:45
class T { void f(int[] a) { for (int x : a) enum E { A } } } //~ J27014 local-enum-below-release-16
