//! tests: J02015 final-catch-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=92b71e03651f12ca
class Foo { void f() { try {} catch (final Exception e) {} } }
