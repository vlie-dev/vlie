//! tests: J13008 lombok-delegate-implements-interface-methods
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6707a25345663980
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/experimental/Delegate.java =====
package lombok.experimental;
public @interface Delegate { Class<?>[] types() default {}; Class<?>[] excludes() default {}; }
// ===== file: p/F.java =====
package p;

import java.util.ArrayList;
import java.util.Collection;
import java.util.List;
import lombok.experimental.Delegate;

// The methods @Delegate gives the class implement Collection's abstract
// ones.
class F implements Collection<String> {
    @Delegate
    private final List<String> list = new ArrayList<>();
}

interface Sizes {
    int size();
}

class G implements Sizes {
    @Delegate(types = Sizes.class)
    private final List<String> list = new ArrayList<>();
}
