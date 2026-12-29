//! verdict: javac 27.0.1.1 reject h=e494971970bb6b07 compiler.err.cant.inherit.diff.arg@4:10
interface I extends Comparable<String> {}
interface J extends Comparable<Integer> {}
abstract class C implements I, J {}
//~^ J13002 parameterizations-through-two-interfaces
