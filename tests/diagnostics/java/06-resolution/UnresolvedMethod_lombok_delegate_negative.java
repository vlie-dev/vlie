//! tests: J06005 lombok-delegate-method-resolves
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fb05db4a454ba20e
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/experimental/Delegate.java =====
package lombok.experimental;
public @interface Delegate { Class<?>[] types() default {}; Class<?>[] excludes() default {}; }
// ===== file: p/Del.java =====
package p;

import java.util.ArrayList;
import java.util.Collection;
import java.util.List;
import lombok.experimental.Delegate;

class Del {
    @Delegate(excludes = Collection.class)
    private final List<String> list = new ArrayList<>();
}
// ===== file: p/Runs.java =====
package p;

import lombok.experimental.Delegate;

class Runs {
    @Delegate(types = Runnable.class)
    private final Thread thread = new Thread();
}
// ===== file: p/Use.java =====
package p;

class Use {
    static int run(Del del, Runs runs) {
        runs.run();
        return del.get(0).length() + del.indexOf("a");
    }
}
