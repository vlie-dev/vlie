//! tests: J09017 raw-callback-reduction
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=771219a26f0ba5d3 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@42:13 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@42:14 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@45:13 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@45:14 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@48:30 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@48:30 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@48:31 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@52:33 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@52:33 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@55:33 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@55:33 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@58:33 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@58:33 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@61:33 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@61:33 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@64:33 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@64:33 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@67:16 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@67:17
import java.util.ArrayList;
import java.util.List;
import java.util.function.Function;
import java.util.function.Supplier;

@SuppressWarnings("rawtypes")
class RawSubList extends ArrayList {}

@SuppressWarnings("rawtypes")
class Calls {
    static List rawSource() {
        return null;
    }

    static List rawOf(String s) {
        return null;
    }

    static <T> void take(List<T> l) {}

    static <T> List<T> pass(List<T> l) {
        return l;
    }

    static <T> List<T> supList(Supplier<List<T>> s) {
        return s.get();
    }

    static <T> List<T> funList(Function<String, List<T>> f) {
        return f.apply("");
    }

    static <T> void takeArr(List<T>[] l) {}

    // Condition: raw types, raw supertypes, raw arrays, lambdas, and method
    // references returning raw types trigger unchecked conversion during
    // constraint reduction, flagging `J09017` and erasing the return type.
    void run(List raw, RawSubList rawSub, List[] rawArr) {
        take(raw);
//          ^ J09017 raw-callback-reduction
//           ^^^ J09011 invocation-argument
        take(rawSub);
//          ^ J09017 raw-callback-reduction
//           ^^^^^^ J09011 invocation-argument
        List<String> a = pass(raw);
//                           ^ J09017 raw-callback-reduction
//                           ^ J09011 erased-invocation-result
//                            ^^^ J09011 invocation-argument
        List<String> b = supList(() -> raw);
//                              ^ J09017 raw-callback-reduction
//                              ^ J09011 erased-invocation-result
        List<String> c = supList(Calls::rawSource);
//                              ^ J09017 raw-callback-reduction
//                              ^ J09011 erased-invocation-result
        List<String> d = funList(x -> raw);
//                              ^ J09017 raw-callback-reduction
//                              ^ J09011 erased-invocation-result
        List<String> e = funList((String x) -> raw);
//                              ^ J09017 raw-callback-reduction
//                              ^ J09011 erased-invocation-result
        List<String> f = funList(Calls::rawOf);
//                              ^ J09017 raw-callback-reduction
//                              ^ J09011 erased-invocation-result
        takeArr(rawArr);
//             ^ J09017 raw-callback-reduction
//              ^^^^^^ J09011 invocation-argument
    }
}
