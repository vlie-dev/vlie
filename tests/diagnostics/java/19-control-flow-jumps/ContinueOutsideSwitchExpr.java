//! verdict: javac 27.0.1.1 reject h=cf24a3c33e385f8e compiler.err.continue.outside.switch.expression@2:59
class Foo { int f(int x) { return switch(x) { case 1 -> { continue; } default -> 0; }; } }
                                                       // ^^^^^^^^^ J19004 continue-out-of-switch-expression
