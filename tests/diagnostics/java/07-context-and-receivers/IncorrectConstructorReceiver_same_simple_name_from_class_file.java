//! tests: J07011 same-simple-name-from-class-file
//! verdict: javac 25.0.5 reject h=4de3391c966f9636 compiler.err.incorrect.constructor.receiver.type@3:37
class String { class I { I(java.lang.String String.this) {} } } //~ J07011 same-simple-name-from-class-file
