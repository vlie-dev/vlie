//! tests: J06004 annotation-value-in-body
//! verdict: javac 27.0.1.1 reject h=8bfb775bf7b2fadc compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@6:15 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@8:15 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@10:20 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@13:19
@interface Mark { int value(); }
class Body {
    void m() {
        @Mark(MISSING) int c = 0;
//            ^^^^^^^ J06004 annotation-value-in-body
        @Mark(GONE) class Local {}
//            ^^^^ J06004 annotation-value-in-body
        for (@Mark(LOOP) int i = 0; i < 1; i++) {}
//                 ^^^^ J06004 annotation-value-in-body
        Runnable r = () -> {
            @Mark(IN_LAMBDA) int z = 0;
//                ^^^^^^^^^ J06004 annotation-value-in-body
        };
    }
}
