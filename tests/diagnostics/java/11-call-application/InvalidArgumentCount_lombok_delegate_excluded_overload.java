//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=ae7fede4041e0efa compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@27:9 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@34:10
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/experimental/Delegate.java =====
package lombok.experimental;
public @interface Delegate { Class<?>[] excludes() default {}; }
// ===== file: p/E.java =====
package p;

import java.util.ArrayList;
import java.util.List;
import lombok.experimental.Delegate;

interface Adds {
    boolean add(String s);
}

// Excluding Adds takes add(String) away; add(int, String) stays, and the
// call doesn't fit it.
class E {
    @Delegate(excludes = Adds.class)
    private final List<String> list = new ArrayList<>();

    void go() {
        add("x");
//~^ J11001 lombok-delegate-excluded-overload
    }
}

class U {
    void go(E e) {
        e.add("b");
//~^ J11001 lombok-delegate-excluded-overload
    }
}
