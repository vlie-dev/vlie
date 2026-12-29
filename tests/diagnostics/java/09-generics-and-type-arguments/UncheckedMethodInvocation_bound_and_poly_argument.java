//! tests: J09017 raw-bound-or-poly-argument
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=a3b616528b586244 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@29:14 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@29:15 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@32:14 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@32:15 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@35:14 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@35:15 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@38:13 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@38:14 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@46:15 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@46:16 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@46:29 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@46:30
import java.util.ArrayList;
import java.util.List;

@SuppressWarnings("rawtypes")
class RawList extends ArrayList {}

class Key<T> {}

class Store {
    <M> M get(Key<M> key) {
        return null;
    }

    <M> void put(Key<M> key, M value) {}
}

@SuppressWarnings("rawtypes")
class Calls<T extends List, U extends ArrayList> {
    static void plain(List<String> l) {}

    static void rows(List<String>[] l) {}

    // Condition: an argument whose raw type is a type variable's bound, a
    // class naming its supertype raw, or the element of an array.
    void run(RawList r, T t, U u, List[] a) {
        plain(r);
//           ^ J09017 raw-bound-or-poly-argument
//            ^ J09011 invocation-argument
        plain(t);
//           ^ J09017 raw-bound-or-poly-argument
//            ^ J09011 invocation-argument
        plain(u);
//           ^ J09017 raw-bound-or-poly-argument
//            ^ J09011 invocation-argument
        rows(a);
//          ^ J09017 raw-bound-or-poly-argument
//           ^ J09011 invocation-argument
    }

    // Condition: an argument that is itself an unchecked generic call,
    // erased, so the enclosing call's other raw argument decides alone.
    void nested(Store from, Store to, Key key) {
        to.put(key, from.get(key));
//            ^ J09017 raw-bound-or-poly-argument
//             ^^^ J09011 invocation-argument
//                          ^ J09017 raw-bound-or-poly-argument
//                           ^^^ J09011 invocation-argument
    }
}
