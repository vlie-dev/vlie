//! tests: J07005 lombok-delegation
//! tests: J13008 lombok-delegation
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f05ee19625a80637
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/experimental/Delegate.java =====
package lombok.experimental;
public @interface Delegate { Class<?>[] types() default {}; Class<?>[] excludes() default {}; }
// ===== file: p/D.java =====
package p;
import lombok.experimental.Delegate;
interface Sizes { int size(); }
abstract class Base implements Sizes {
    @Delegate private final Sizes delegate = () -> 1;
}
class D extends Base { int use() { return super.size(); } }

class Gained {
    @Delegate private final Sizes delegate = () -> 1;
}
class Child extends Gained { int use() { return super.size(); } }
