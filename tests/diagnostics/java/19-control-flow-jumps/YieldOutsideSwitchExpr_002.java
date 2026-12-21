//! verdict: javac 25.0.5 reject h=a4d9392ea04eae6a compiler.err.no.switch.expression@2:38
class Foo { void bar() { if (true) { yield 0; } } }
                                  // ^^^^^^^^ J19005 no-enclosing-switch-expression
