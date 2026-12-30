//! processors: lombok
//! verdict: javac 27.0.1.1 accept h=834e05ff2fc5a83e compiler.warn.proc.messager@37:1
// ===== file: q/lombok.config =====
lombok.jacksonized.jacksonVersion += 2
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/Builder.java =====
package lombok;
public @interface Builder { String builderMethodName() default "builder"; String buildMethodName() default "build"; String builderClassName() default ""; boolean toBuilder() default false; String setterPrefix() default ""; }
// ===== file: lombok/extern/jackson/Jacksonized.java =====
package lombok.extern.jackson;
public @interface Jacksonized {}
// ===== file: com/fasterxml/jackson/databind/annotation/JsonDeserialize.java =====
package com.fasterxml.jackson.databind.annotation;
public @interface JsonDeserialize { Class<?> builder() default Void.class; }
// ===== file: com/fasterxml/jackson/databind/annotation/JsonPOJOBuilder.java =====
package com.fasterxml.jackson.databind.annotation;
public @interface JsonPOJOBuilder { String withPrefix() default "with"; String buildMethodName() default "build"; }
// ===== file: q/Q.java =====
package q;

// The configuration names the Jackson version, so Lombok asks nothing.
@lombok.extern.jackson.Jacksonized
@lombok.Builder
public class Q {
    int b;
}
// ===== file: p/J.java =====
package p;

import lombok.Builder;
import lombok.extern.jackson.Jacksonized;

// With no Jackson version configured, Lombok asks for one and writes
// Jackson 2's annotations.
@Jacksonized
//~^ J33060 lombok-jacksonized-asks-for-a-version
@Builder
class J {
    int a;

    J copy() {
        return J.builder().a(a).build();
    }
}
