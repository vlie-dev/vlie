//! verdict: javac 27.0.1.1 reject h=bd70341aee62ef77 compiler.err.break.outside.switch.expression@6:25 compiler.err.missing.ret.stmt@11:5
class Foo {
    int f(int x) {
        OUT: while (true) {
            return switch (x) {
                case 0: break OUT;
//                      ^^^^^^^^^^ J19002 labeled-break-out-of-switch-expression
                default: yield 0;
            };
        }
    }
//~^ J20003
}
