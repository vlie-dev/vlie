//! verdict: javac 27.0.1.1 reject h=eb35dad18f73fb11 compiler.err.continue.outside.switch.expression@6:25
class Foo {
    int f(int x) {
        OUT: while (true) {
            return switch (x) {
                case 0: continue OUT;
//                      ^^^^^^^^^^^^^ J19004 labeled-continue-out-of-switch-expression
                default: yield 0;
            };
        }
    }
}
