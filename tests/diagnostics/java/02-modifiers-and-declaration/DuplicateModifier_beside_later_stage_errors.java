//! verdict: javac 27.0.1.1 reject h=59628a5f09b74520 compiler.err.repeated.modifier@3:11 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@5:13
class C {
    final final int y = 1;
//        ^^^^^ J02008 beside-later-stage-errors
    int x = "s";
//~^ J08001
}
