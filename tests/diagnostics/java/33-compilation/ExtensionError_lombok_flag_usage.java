//! tests: J33059 lombok-flag-usage-error
//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=eb7e2d26fda8f0db compiler.err.proc.messager@17:1
// ===== file: lombok.config =====
lombok.data.flagUsage = ERROR
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/Data.java =====
package lombok;
public @interface Data { String staticConstructor() default ""; }
// ===== file: p/Flagged.java =====
package p;

import lombok.Data;

@Data
//~^ J33059 lombok-flag-usage-error
class Flagged {
    int a;
}
