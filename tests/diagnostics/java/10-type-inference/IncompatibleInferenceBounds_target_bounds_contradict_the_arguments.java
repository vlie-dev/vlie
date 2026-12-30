//! tests: J10002 target-bounds-contradict-the-arguments
//! verdict: javac 27.0.1.1 reject h=489836070148adf6 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@14:30 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@17:19 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@21:27 compiler.err.prob.found.req(compiler.misc.infer.no.conforming.instance.exists,-)@22:33 compiler.err.prob.found.req(compiler.misc.infer.no.conforming.instance.exists,-)@23:30
// A generic invocation whose target's constraint reduces, but whose bounds
// then contradict the arguments', fails its inference at the invocation,
// once; a return type that can't fit the target at all is the assignment's
// mismatch instead.
import java.util.List;
import java.util.Set;

class TargetBounds {
    static <T> List<T> one(T t) { return null; }
    static <T> T id(T t) { return t; }

    List<Integer> field = one("x"); //~ J10002 target-bounds-contradict-the-arguments

    List<Integer> returned() {
        return one("x"); //~ J10002 target-bounds-contradict-the-arguments
    }

    void use() {
        Integer boxed = id("x"); //~ J10002 target-bounds-contradict-the-arguments
        Set<Integer> other = one(1); //~ J08001
        String text = List.of(1); //~ J08001
    }
}
