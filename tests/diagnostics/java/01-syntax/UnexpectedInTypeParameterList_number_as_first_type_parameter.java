//! verdict: javac 27.0.1.1 reject h=882294a67bf4bc14 compiler.err.expected@2:11
class Foo<123> { }
       // ^^^ J01061 number-as-first-type-parameter
