//! tests: J09017 b2-unchecked-suppresses-target
//! xlint: unchecked
//! verdict: javac 27.0.1.1 reject h=66f562b175160588 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@26:27 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@26:27 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@29:28 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@31:26 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@31:26 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@31:33
import java.util.List;
import java.util.function.Function;

@SuppressWarnings("rawtypes")
class TargetSuppression {
    static <T> T funRet(Function<String, List<T>> f) {
        return null;
    }

    static <A, B> B funRet2(Function<A, List<B>> f) {
        return null;
    }

    static <A, B> A chain(Function<A, Integer> f1, Function<String, List<B>> f2) {
        return null;
    }

    // Condition: a ground-input callback reduces in B2 before return-target
    // incorporation (B3), suppressing the target and leaving `T` / `A` as
    // `Object`; an open-input callback waits until after B3, so `B` takes the
    // target `String` and only `J09017` fires.
    void run(List raw) {
        String s1 = funRet(x -> raw);
//                        ^ J09017 b2-unchecked-suppresses-target
//                  ^^^^^^^^^^^^^^^^ J08001
        String s2 = funRet2(x -> raw);
//                         ^ J09017 b2-unchecked-suppresses-target
        String s3 = chain(x -> x.length(), u -> raw);
//                       ^ J09017 b2-unchecked-suppresses-target
//                  ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J08001
//                             ^^^^^^^^^^ J06005
    }
}
