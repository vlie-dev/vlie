//! tests: J08001 unresolved-type-argument-cascade
//! verdict: javac 27.0.1.1 reject h=4042881989feab0c compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@10:14
import java.util.ArrayList;
import java.util.List;

// `Missing` names no type, so `List<Missing>` is a list of an unknown type,
// which javac reports only where the name is written, not at the assignment.
class Holder {
    void fill() {
        List<Missing> names = new ArrayList<String>();
//~^ J06007
    }
}
