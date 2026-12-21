//! verdict: javac 25.0.5 reject h=7ed1238a8cb5be89 compiler.err.break.outside.switch.expression@2:59
class Foo { int f(int x) { return switch(x) { case 2 -> { break; } default -> 0; }; } }
                                                       // ^^^^^^ J19002 break-out-of-switch-expression
