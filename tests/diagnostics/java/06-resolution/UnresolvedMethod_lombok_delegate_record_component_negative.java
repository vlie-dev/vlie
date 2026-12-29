//! tests: J06005 lombok-delegate-on-a-record-component-resolves
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b4cd051a067f5fb2
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/experimental/Delegate.java =====
package lombok.experimental;
public @interface Delegate { Class<?>[] types() default {}; Class<?>[] excludes() default {}; }
// ===== file: p/Names.java =====
package p;

import java.util.List;
import lombok.experimental.Delegate;

record Names(@Delegate List<String> names, @Delegate(types = Runnable.class) Thread worker) {}
// ===== file: p/Use.java =====
package p;

class Use {
    static int count(Names names) {
        names.run();
        return names.size() + names.get(0).length() + names.names().size();
    }
}
