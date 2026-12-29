//! verdict: javac 27.0.1.1 reject h=1e166ce3a9ef5e86 compiler.err.not.loop.label@6:25
class Foo {
    int f(int x) {
        L: {
            return switch (x) {
                case 0: continue L;
//                      ^^^^^^^^^^^ J19009 continue-to-block-across-switch-expression
                default: yield 0;
            };
        }
    }
}
