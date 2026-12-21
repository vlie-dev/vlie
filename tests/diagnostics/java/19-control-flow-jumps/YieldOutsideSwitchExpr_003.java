//! verdict: javac 25.0.5 reject h=cf51890184c2ba1b compiler.err.no.switch.expression@2:41
class Foo { void baz(int x) { for(;;) { yield x; } } }
                                     // ^^^^^^^^ J19005 no-enclosing-switch-expression
