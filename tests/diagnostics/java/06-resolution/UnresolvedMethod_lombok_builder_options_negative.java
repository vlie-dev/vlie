//! tests: J06005 lombok-builder-options-resolve
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2a5bd3c64b42f16e
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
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
// ===== file: lombok/With.java =====
package lombok;
public @interface With { AccessLevel value() default AccessLevel.PUBLIC; }
// ===== file: p/Job.java =====
package p;

import java.util.List;
import lombok.Builder;

@Builder(builderMethodName = "make", buildMethodName = "done", builderClassName = "Maker",
        setterPrefix = "with", toBuilder = true)
public class Job<T> {
    private String name;
    @Builder.Default private int retries = 3;
    private List<T> inputs;
}
// ===== file: p/Pair.java =====
package p;

import lombok.Builder;
import lombok.With;

@Builder
@With
public record Pair(String left, int right) {}
// ===== file: p/Use.java =====
package p;

import java.util.List;

class Use {
    static Object run() {
        Job<String> job = Job.<String>make().withName("n").withRetries(2).withInputs(List.of("a")).done();
        Job.Maker<String> again = job.toBuilder();
        Pair pair = Pair.builder().left("l").right(1).build().withRight(2).withLeft("m");
        return again.done().toString() + pair.left();
    }
}
