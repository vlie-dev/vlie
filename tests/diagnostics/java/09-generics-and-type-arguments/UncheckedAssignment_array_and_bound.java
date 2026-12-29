//! tests: J09011 raw-array-raw-supertype-or-bound
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=db4581b57a15e3fd compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@18:28 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@20:34 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@22:31 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@24:34 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@26:28 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@29:26 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@31:30 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@34:26 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@36:26
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;

@SuppressWarnings("rawtypes")
class RawList extends ArrayList {}

@SuppressWarnings("rawtypes")
class Holder<T extends List, U extends ArrayList> {
    List[][] grid;

    void run(Holder<?, ?> h, RawList r, T t, U u, List[] rows, RawList[] lists) {
        // Condition: an array of a raw type to an array of a parameterized
        // one, an element read from a raw array's array included.
        List<String>[] a = rows;
//                         ^^^^ J09011 raw-array-raw-supertype-or-bound
        Collection<String>[] b = rows;
//                               ^^^^ J09011 raw-array-raw-supertype-or-bound
        List<String>[][] c = h.grid;
//                            ^ J09011 raw-array-raw-supertype-or-bound
        List<String>[] d = h.grid[0];
//                               ^ J09011 raw-array-raw-supertype-or-bound
        List<String>[] e = lists;
//                         ^^^^^ J09011 raw-array-raw-supertype-or-bound
        // Condition: a class whose clause names its supertype raw.
        List<String> f = r;
//                       ^ J09011 raw-array-raw-supertype-or-bound
        Iterable<String> g = r;
//                           ^ J09011 raw-array-raw-supertype-or-bound
        // Condition: a type variable whose bound is raw.
        List<String> k = t;
//                       ^ J09011 raw-array-raw-supertype-or-bound
        List<String> m = u;
//                       ^ J09011 raw-array-raw-supertype-or-bound
    }
}
