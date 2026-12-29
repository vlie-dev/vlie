//! tests: J06005 lombok-nested-value-builder-resolves
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1bd80467164fc35b
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/NonNull.java =====
package lombok;
public @interface NonNull {}
// ===== file: lombok/Value.java =====
package lombok;
public @interface Value { String staticConstructor() default ""; }
// ===== file: lombok/Builder.java =====
package lombok;
public @interface Builder {
    @interface Default {}
    String builderMethodName() default "builder";
    String buildMethodName() default "build";
    String builderClassName() default "";
    boolean toBuilder() default false;
    AccessLevel access() default AccessLevel.PUBLIC;
    String setterPrefix() default "";
}
// ===== file: p/Manifest.java =====
package p;

import java.util.List;
import lombok.Builder;
import lombok.NonNull;
import lombok.Value;

@Value
@Builder
public class Manifest {
    @NonNull
    List<Entry> entries;

    @Value
    @Builder
    public static class Entry {
        @NonNull
        String name;
        int major;
    }
}
// ===== file: p/Use.java =====
package p;

import java.util.List;

class Use {
    static String first() {
        Manifest.Entry entry = Manifest.Entry.builder().name("a").major(1).build();
        Manifest.Entry.EntryBuilder again = Manifest.Entry.builder();
        Manifest manifest = Manifest.builder().entries(List.of(entry)).build();
        return manifest.getEntries().get(0).getName() + entry.getMajor() + again.build();
    }
}
