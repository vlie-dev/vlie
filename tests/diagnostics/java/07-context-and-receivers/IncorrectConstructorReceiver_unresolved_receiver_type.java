//! tests: J07011 unresolved-receiver-type
//! verdict: javac 27.0.1.1 reject h=5ba2363863f4c725 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@3:23
class O { class I { I(Missing O.this) {} } } //~ J06007
