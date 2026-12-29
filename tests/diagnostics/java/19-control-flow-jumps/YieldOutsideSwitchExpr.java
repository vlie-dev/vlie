//! verdict: javac 27.0.1.1 reject h=9d7a8e03f407643e compiler.err.no.switch.expression@2:26
class Foo { void foo() { yield 1; } }
                      // ^^^^^^^^ J19005 no-enclosing-switch-expression
