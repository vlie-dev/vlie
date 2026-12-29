//! tests: J09017 nested-propagation-and-erasure
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=ba3177061062c5a9 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@70:27 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@72:12 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@74:28 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@80:28 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@82:37 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@82:37 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@82:46 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@82:46 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@87:31 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@89:28 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@91:27 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@91:37 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@105:17 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@105:22 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@105:22 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@109:37 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@109:37 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@115:16 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@117:29 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@117:29 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@120:29 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@120:29
import java.util.List;
import java.util.function.Function;
import java.util.function.Supplier;

@SuppressWarnings("rawtypes")
class NestedPropagationAndErasure {
    static <V> V id(V v) {
        return v;
    }

    static <T> List<T> idList(List<T> l) {
        return l;
    }

    static <T extends List<String>, U> U second(T t, U u) {
        return u;
    }

    static <T extends List<String>, U> void two(T t, U u) {}

    static <T> T pick(Function<String, List<T>> f, T t) {
        return t;
    }

    static <T> List<T> pickList(Function<String, List<T>> f, T t) {
        return null;
    }

    static <T> T pickTwo(Function<String, List<T>> f, Function<String, T> g) {
        return null;
    }

    static <A, T> List<T> late(Function<A, List<T>> f) {
        return null;
    }

    static <A, T> List<T> late2(Function<A, List<T>> f, A a) {
        return null;
    }

    static <V extends List<String>> V bounded(V v) {
        return v;
    }

    static <A, T> T lateT(Function<A, T> f) {
        return null;
    }

    static <A, T extends List<String>> T lateBounded(Function<A, T> f) {
        return null;
    }

    static <T> T sup(Supplier<T> s) {
        return s.get();
    }

    static void takeList(List<String> l) {}

    // Condition: enclosing queued bounds drain under the enclosing owner before
    // joining nested calls, unchecked nested calls solve from their own
    // arguments without a target and erase the instantiated return type,
    // propagated nested calls stay clean on late-released callbacks without
    // J09011 on their lambda results, and released-callback incorporation
    // charges enclosing bounds to the enclosing invocation.
    void run(List raw) {
        // 1. Enclosing queued bounds belong to the enclosing call, not `id`.
        String s1 = second(raw, id("x"));
//                        ^ J09017 nested-propagation-and-erasure
        two(raw, id("x"));
//         ^ J09017 nested-propagation-and-erasure
        String s1b = second(raw, id(id("x")));
//                         ^ J09017 nested-propagation-and-erasure

        // 2. Unchecked nested calls solve from their arguments and erase the
        // instantiated return type (`String` stays `String`, `List<String>`
        // erases to `List`).
        String b2 = id(pick(x -> raw, "a"));
//                         ^ J09017 nested-propagation-and-erasure
        List<String> b2List = idList(pickList(x -> raw, "a"));
//                                  ^ J09017 nested-propagation-and-erasure
//                                  ^ J09011 erased-invocation-result
//                                           ^ J09017 nested-propagation-and-erasure
//                                           ^ J09011 invocation-argument
        String e3 = id(pickTwo(x -> raw, y -> "a"));
//                            ^ J09017 nested-propagation-and-erasure
        String e4 = id(pick(x -> raw, id("a")));
//                         ^ J09017 nested-propagation-and-erasure
        String e6 = second(raw, pick(x -> raw, "a"));
//                        ^ J09017 nested-propagation-and-erasure
//                                  ^ J09017 nested-propagation-and-erasure

        // 3. Propagated nested calls stay clean when a stuck callback releases
        // during the enclosing solve, and keep J09011 off the lambda result.
        List<String> a3 = id(late(x -> raw));
        List<String> b3 = idList(late(x -> raw));
        List<String> c3 = id(late2(x -> raw, "a"));
        List<String> d3 = idList(late2(x -> raw, "a"));
        List<String> s3 = sup(() -> late(x -> raw));

        // Near miss: non-generic outer call does not propagate `late`, and a
        // direct non-nested call still warns on itself.
        takeList(late(x -> raw));
//              ^ J09017 nested-propagation-and-erasure
//                   ^ J09017 nested-propagation-and-erasure
//                   ^ J09011 invocation-argument
        List<String> dDirect = late2(x -> raw, "a");
//                                  ^ J09017 nested-propagation-and-erasure
//                                  ^ J09011 erased-invocation-result

        // 4. Incorporation after releasing a stuck callback attributes
        // enclosing-bound unchecked conversion to the enclosing call.
        bounded(lateT(x -> raw));
//             ^ J09017 nested-propagation-and-erasure
        List<String> e1 = id(lateBounded(x -> raw));
//                          ^ J09017 nested-propagation-and-erasure
//                          ^ J09011 erased-invocation-result
        List<String> t1 = id(lateT(x -> raw));
//                          ^ J09017 nested-propagation-and-erasure
//                          ^ J09011 erased-invocation-result
    }
}
