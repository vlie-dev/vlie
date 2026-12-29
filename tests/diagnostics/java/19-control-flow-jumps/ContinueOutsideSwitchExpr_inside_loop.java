//! verdict: javac 27.0.1.1 reject h=7d29f1bdb5e8737c compiler.err.continue.outside.switch.expression@6:29
class Foo {
    int f(int x) {
        for (int i = 0; ; i++) {
            int r = switch (x) {
                case 0 -> { continue; }
//                          ^^^^^^^^^ J19004 continue-in-switch-expression-inside-loop
                default -> 0;
            };
            return r;
        }
    }
}
