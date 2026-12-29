//! tests: J09011 invocation-argument
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=c05d9d0378a1616f compiler.warn.unchecked.varargs.non.reifiable.type@19:38 compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@25:13 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@25:14 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@35:12 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@35:13 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@35:18 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@39:12 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@39:13 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@42:12 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@42:13 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@48:13 compiler.warn.unchecked.generic.array.creation@50:13 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@50:13 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@50:14 compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@54:9 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@54:19
import java.util.List;
import java.util.Map;

@SuppressWarnings("rawtypes")
class Calls {
    static void plain(List<String> l) {}

    static void two(List<String> a, List<Integer> b) {}

    static <T> void gen(List<T> l) {}

    static <K, V> void map(Map<K, V> m) {}

    static <T> void wide(List<? extends T> l) {}

    static void each(List<String>... ls) {}
    //~^ J09015 non-reifiable-varargs-without-safe-varargs

    Calls(List<String> l) {}

    Calls(List raw, int i) {
        this(raw);
//          ^ J09017 raw-argument
//           ^^^ J09011 invocation-argument
    }

    // Condition: each raw argument against its formal, a generic method's
    // with its type arguments inferred, a variable-arity element's and a
    // constructor's.
    @SuppressWarnings("varargs")
    void run(List raw, Map rawMap) {
        two(raw, raw);
//         ^ J09017 raw-argument
//          ^^^ J09011 invocation-argument
//               ^^^ J09011 invocation-argument
        gen(raw);
//         ^ J09017 raw-argument
//          ^^^ J09011 invocation-argument
        map(rawMap);
//         ^ J09017 raw-argument
//          ^^^^^^ J09011 invocation-argument
        // Condition: near miss, an unchecked invocation infers `T` from its
        // arguments alone, as `Object`, so the formal reads
        // `List<? extends Object>`, which takes a raw `List`.
        wide(raw);
//          ^ J09017 raw-argument
        each(raw);
//          ^ J09016 declared-non-reifiable-element
//          ^ J09017 raw-argument
//           ^^^ J09011 invocation-argument
        new Calls(raw);
//      ^^^ J09017 raw-argument
//                ^^^ J09011 invocation-argument
    }
}
