//! tests: J08001 raw-member-return-type
//! verdict: javac 27.0.1.1 reject h=231d2e5289533b38 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@24:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@32:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@34:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@36:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@38:32
// A method reached through a raw type returns the erasure of its declared
// return type (JLS 4.8): `T` erases to `CharSequence`, `E` of a raw `List` to
// `Object`, and `List<String>` to a raw `List` whose element is `Object`,
// whether the member is a source or a classpath one, called through a
// receiver or unqualified in a class extending the raw type.
import java.util.ArrayList;
import java.util.List;

class Box<T extends CharSequence> {
    T plain() {
        return null;
    }

    <U extends T> List<U> each() {
        return null;
    }
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Sub extends Box {
    void g() {
        String s = plain();
        //         ^ J08001 raw-member-return-type
    }
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Use {
    void f(Box b, List l, ArrayList a) {
        String s = b.plain();
        //         ^ J08001 raw-member-return-type
        String t = l.get(0);
        //         ^ J08001 raw-member-return-type
        String u = a.get(0);
        //         ^ J08001 raw-member-return-type
        String v = b.each().get(0);
        //         ^ J08001 raw-member-return-type
    }
}
