//! verdict: javac 25.0.5 reject h=757700e1c398d50e compiler.err.break.outside.switch.expression@2:59
class Foo { int f(int x) { return switch(x) { case 3 -> { break; } default -> 0; }; } }
                                                       // ^^^^^^ J19002 break-out-of-switch-expression
