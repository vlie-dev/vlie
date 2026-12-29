//! tests: J09011 erased-invocation-result
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=4f34186f28b87e81 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@42:54 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@42:54 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@45:30 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@45:30 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@45:31 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@49:25 compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@49:25 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@57:41 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@59:33 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@61:41 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@63:40 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@70:23
import java.util.Collection;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;

class Generic<T> {
    Optional<List<String>> get() {
        return null;
    }

    List<T> items() {
        return null;
    }
}

@SuppressWarnings("rawtypes")
class RawSub extends Generic {}

abstract class Outer<M> {
    class Inner {}

    static <T> T make(Class<T> type) {
        return null;
    }
}

@SuppressWarnings("rawtypes")
abstract class Results<M> extends Outer<M> {
    static <T> List<T> same(List<T> l) {
        return l;
    }

    // Condition: an invocation applicable only by an unchecked conversion
    // has the erasure of its type, a diamond creation's included.
    void unchecked(List raw) {
        List<String> a = Collections.unmodifiableList(raw);
//                                                   ^ J09017 raw-argument
//                                                   ^ J09011 erased-invocation-result
        List<String> b = same(raw);
//                           ^ J09017 raw-argument
//                           ^ J09011 erased-invocation-result
//                            ^^^ J09011 invocation-argument
        Set<String> c = new HashSet<>(raw);
//                      ^^^ J09017 raw-argument
//                      ^^^ J09011 erased-invocation-result
    }

    // Condition: an instance method reached through a raw type has the
    // erasure of its declared type.
    void raw(Generic g, RawSub s, Map m) {
        Optional<List<String>> a = g.get();
//                                      ^ J09011 erased-invocation-result
        List<String> b = g.items();
//                              ^ J09011 erased-invocation-result
        Optional<List<String>> c = s.get();
//                                      ^ J09011 erased-invocation-result
        Collection<Object> d = m.keySet();
//                                     ^ J09011 erased-invocation-result
    }

    // Condition: an inner class's literal names the erased class, raw, so
    // `T` is the raw member class.
    void literal() {
        Inner i = make(Inner.class);
//                    ^ J09011 erased-invocation-result
    }
}
