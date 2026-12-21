//! verdict: javac 25.0.5 reject h=d7a19616f9bc9ef1 compiler.err.continue.outside.switch.expression@2:59
class Foo { int f(int x) { return switch(x) { case 2 -> { continue; } default -> 0; }; } }
                                                       // ^^^^^^^^^ J19004 continue-out-of-switch-expression
