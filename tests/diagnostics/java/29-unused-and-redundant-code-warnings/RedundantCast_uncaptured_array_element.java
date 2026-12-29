//! xlint: cast
//! verdict: javac 27.0.1.1 accept h=6929d54c6b15df99 compiler.warn.redundant.cast@10:24
// javac doesn't capture an array element's value (`Attr.visitIndexed`), so a
// cast of one to its own wildcard type is redundant, where the same cast of a
// variable is not.
import java.util.List;

class ElementCasts {
    Object element(List<?>[] lists, List<?> list) {
        Object first = (List<?>) lists[0];
        //~^ J29002 cast-to-its-own-type
        return (List<?>) list;
    }
}
