//! verdict: javac 27.0.1.1 reject h=082d3b85ba68affd compiler.err.break.outside.switch.expression@6:29 compiler.err.missing.ret.stmt@12:5
class Foo {
    int f(int x) {
        while (true) {
            int r = switch (x) {
                case 0 -> { break; }
//                          ^^^^^^ J19002 break-in-switch-expression-inside-loop
                default -> 0;
            };
            return r;
        }
    }
//~^ J20003
}
