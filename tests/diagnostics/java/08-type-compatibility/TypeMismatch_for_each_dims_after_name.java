//! tests: J08001 for-each-dims-after-name
//! verdict: javac 27.0.1.1 reject h=0c6ab2736380496f compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@15:30 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@17:37
// Brackets after an enhanced `for` variable's name, annotated or not, add
// dimensions to its declared type (JLS 14.14.2, 10.2), so an element of
// the iterable's element type doesn't convert to it.
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.List;

class Dims {
    @Target(ElementType.TYPE_USE)
    @interface Mark { }

    void m(List<String> names) {
        for (String name[] : names) { }
//                           ^ J08001 for-each-dims-after-name
        for (String name @Mark [] : names) { }
//                                  ^ J08001 for-each-dims-after-name
    }
}
