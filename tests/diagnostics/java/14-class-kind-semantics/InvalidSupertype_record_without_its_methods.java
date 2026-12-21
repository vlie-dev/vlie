//! tests: J14021 class-extends-record-without-its-methods
//! verdict: javac 25.0.5 reject h=72f048323e949444 compiler.err.invalid.supertype.record@3:1
class Tuple extends Record {}
//~^ J14021 class-extends-record-without-its-methods
