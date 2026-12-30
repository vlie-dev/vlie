//! tests: J08048 conditional-or-switch-body-for-void-target
//! verdict: javac 27.0.1.1 reject h=ced59accab8634be compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@5:37 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@7:33
class Choices {
    void pick(boolean flag, int index, Object a, Object b) {
        Runnable first = () -> flag ? a : b;
//~^ J08048 conditional-or-switch-body-for-void-target
        Runnable second = () -> switch (index) { case 0 -> a; default -> b; };
//~^ J08048 conditional-or-switch-body-for-void-target
    }
}
