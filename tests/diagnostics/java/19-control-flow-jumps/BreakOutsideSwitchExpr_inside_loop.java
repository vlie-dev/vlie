//! verdict: javac 27.0.1.1 reject h=76b43e399eb285e0 compiler.err.break.outside.switch.expression@6:29 compiler.err.missing.ret.stmt@12:5 compiler.err.continue.outside.switch.expression@18:29 compiler.err.missing.ret.stmt@24:5 compiler.err.break.outside.switch.expression@29:42 compiler.err.missing.ret.stmt@33:5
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

    int g(int x) {
        do {
            int r = switch (x) {
                case 0 -> { continue; }
//                          ^^^^^^^^^ J19004
                default -> 0;
            };
            return r;
        } while (false);
    }
//~^ J20003

    int h(int x) {
        while (true) {
            if (switch (x) { case 0 -> { break; } default -> true; }) return 1;
//                                       ^^^^^^ J19002
            return 2;
        }
    }
//~^ J20003
}
