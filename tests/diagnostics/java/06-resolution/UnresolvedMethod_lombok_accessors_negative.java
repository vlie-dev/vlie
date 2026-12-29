//! tests: J06005 lombok-accessors-fluent-chain-prefix-resolve
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=51a9a3b3657921a2
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/Getter.java =====
package lombok;
public @interface Getter { AccessLevel value() default AccessLevel.PUBLIC; boolean lazy() default false; }
// ===== file: lombok/Setter.java =====
package lombok;
public @interface Setter { AccessLevel value() default AccessLevel.PUBLIC; }
// ===== file: lombok/experimental/Accessors.java =====
package lombok.experimental;
public @interface Accessors {
    boolean fluent() default false;
    boolean chain() default false;
    boolean makeFinal() default false;
    String[] prefix() default {};
}
// ===== file: p/Fluent.java =====
package p;

import lombok.Getter;
import lombok.Setter;
import lombok.experimental.Accessors;

@Accessors(fluent = true)
@Getter
@Setter
class Fluent {
    int size;
    boolean open;
}
// ===== file: p/Chain.java =====
package p;

import lombok.Setter;
import lombok.experimental.Accessors;

@Accessors(chain = true)
@Setter
class Chain {
    int size;
    String name;
}
// ===== file: p/Prefixed.java =====
package p;

import lombok.Getter;
import lombok.Setter;
import lombok.experimental.Accessors;

@Accessors(prefix = {"m", "_"})
@Getter
@Setter
class Prefixed {
    int mCount;
    String _name;
}
// ===== file: p/Lazy.java =====
package p;

import lombok.Getter;

class Lazy {
    @Getter(lazy = true) private final String cached = "x";
}
// ===== file: p/Use.java =====
package p;

class Use {
    static String run(Fluent f, Chain c, Prefixed x, Lazy l) {
        int size = f.size(3).open(true).size();
        boolean open = f.open();
        Chain chained = c.setSize(1).setName("n");
        x.setCount(2);
        x.setName("x");
        return x.getName() + x.getCount() + size + open + chained + l.getCached();
    }
}
