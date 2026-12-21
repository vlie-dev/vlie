//! verdict: javac 25.0.5 reject h=b922c32ad5aab6fe compiler.err.break.outside.switch.expression@2:59
class Foo { int f(int x) { return switch(x) { case 1 -> { break; } default -> 0; }; } }
                                                       // ^^^^^^ J19002 break-out-of-switch-expression
