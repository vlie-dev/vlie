//! verdict: javac 27.0.1.1 reject h=13ca9af0dd1a39b8 compiler.err.guard.has.constant.expression.false@6:32 compiler.err.guard.has.constant.expression.false@8:35 compiler.err.guard.has.constant.expression.false@10:30
class T {
    static final boolean OFF = false;
    void a(Object o) {
        switch (o) {
            case String s when false -> {}
//                             ^^^^^ J22008 false-literal-guard
            case Integer i when 1 > 2 -> {}
//                              ^^^^^ J22008 false-constant-expression-guard
            case Long l when OFF -> {}
//                           ^^^ J22008 false-constant-expression-guard
            default -> {}
        }
    }
}
