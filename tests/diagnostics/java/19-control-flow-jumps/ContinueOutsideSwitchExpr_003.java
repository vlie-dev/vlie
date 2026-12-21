//! verdict: javac 25.0.5 reject h=8805de6789b2a100 compiler.err.continue.outside.switch.expression@2:59
class Foo { int f(int x) { return switch(x) { case 3 -> { continue; } default -> 0; }; } }
                                                       // ^^^^^^^^^ J19004 continue-out-of-switch-expression
