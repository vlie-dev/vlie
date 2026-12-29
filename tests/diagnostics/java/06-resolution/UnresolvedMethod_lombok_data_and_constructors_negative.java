//! tests: J06005 lombok-data-and-constructors-resolve
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b68f5c2a55db138a
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/NonNull.java =====
package lombok;
public @interface NonNull {}
// ===== file: lombok/Data.java =====
package lombok;
public @interface Data { String staticConstructor() default ""; }
// ===== file: lombok/NoArgsConstructor.java =====
package lombok;
public @interface NoArgsConstructor {
    String staticName() default "";
    AccessLevel access() default AccessLevel.PUBLIC;
    boolean force() default false;
}
// ===== file: lombok/AllArgsConstructor.java =====
package lombok;
public @interface AllArgsConstructor {
    String staticName() default "";
    AccessLevel access() default AccessLevel.PUBLIC;
}
// ===== file: lombok/RequiredArgsConstructor.java =====
package lombok;
public @interface RequiredArgsConstructor {
    String staticName() default "";
    AccessLevel access() default AccessLevel.PUBLIC;
}
// ===== file: p/Item.java =====
package p;

import lombok.Data;
import lombok.NonNull;

@Data
public class Item {
    private final String id;
    private String label;
    @NonNull private String owner;
    private boolean done;
}
// ===== file: p/Point.java =====
package p;

import lombok.AllArgsConstructor;
import lombok.NoArgsConstructor;
import lombok.NonNull;
import lombok.RequiredArgsConstructor;

@NoArgsConstructor
@AllArgsConstructor(staticName = "of")
@RequiredArgsConstructor
public class Point {
    private final int x = 0;
    private String label;
    @NonNull private String key;
}
// ===== file: p/Use.java =====
package p;

class Use {
    static String run() {
        Item item = new Item("id", "owner");
        item.setLabel(item.getId());
        item.setOwner(item.getOwner());
        item.setDone(!item.isDone());
        Point none = new Point();
        Point required = new Point("key");
        Point all = Point.of("label", "key");
        return item.getLabel() + none + required + all;
    }
}
