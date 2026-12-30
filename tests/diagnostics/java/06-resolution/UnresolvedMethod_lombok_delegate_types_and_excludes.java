//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=086465a9aa384b99 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@50:10
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/experimental/Delegate.java =====
package lombok.experimental;
public @interface Delegate { Class<?>[] types() default {}; Class<?>[] excludes() default {}; }
// ===== file: p/D.java =====
package p;

import java.util.ArrayList;
import java.util.List;
import lombok.experimental.Delegate;

interface Adds {
    boolean add(String s);
}

interface Sizes {
    int size();
}

// `types` limits the methods to those types', and `excludes` takes away
// those an excluded type declares; the class's own bodies call them
// unqualified.
class D {
    @Delegate(types = {Adds.class, Sizes.class})
    private final List<String> list = new ArrayList<>();

    int count() {
        return size();
    }
}

class E {
    @Delegate(excludes = Adds.class)
    private final List<String> list = new ArrayList<>();

    boolean go() {
        add(0, "x");
        return isEmpty();
    }
}

class U {
    void go(D d, E e) {
        d.add("a");
        d.size();
        d.isEmpty();
//~^ J06005 lombok-delegate-types-and-excludes-limit-the-methods
        e.size();
        e.add(0, "c");
    }
}
