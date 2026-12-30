//! tests: J09017 diamond-raw-argument
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=de9b7e6343990017 compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@17:13 compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@19:20 compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@21:9 compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@23:27
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;

@SuppressWarnings("rawtypes")
class Copies {
    // Condition: a diamond's constructor meets the raw argument with the
    // class's own `E` still open, so `Collection<? extends E>` needs the
    // unchecked conversion whatever `E` is inferred as (spoon's
    // `ListParameterInfo.castTo`).
    Object copy(Object o, Set s, List l) {
        o = new ArrayList<>((Set) o);
        //~^ J09017 diamond-raw-argument
        Object a = new LinkedHashSet<>(l);
        //~^ J09017 diamond-raw-argument
        new ArrayList<>(s);
        //~^ J09017 diamond-raw-argument
        Collection<?> d = new ArrayList<>(s);
        //~^ J09017 diamond-raw-argument
        return a;
    }

    // Near miss: a parameterized argument.
    Object typed(Set<String> s) {
        return new ArrayList<>(s);
    }
}
