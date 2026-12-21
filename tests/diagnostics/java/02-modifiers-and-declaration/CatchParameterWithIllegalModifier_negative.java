//! tests: J02015 final-catch-parameter
//! expect: none
//! verdict: javac 25.0.5 accept h=92b71e03651f12ca
class Foo { void f() { try {} catch (final Exception e) {} } }
