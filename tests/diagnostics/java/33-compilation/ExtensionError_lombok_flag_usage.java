//! tests: J33059 lombok-flag-usage-error
//! processors: lombok
//! verdict: javac 25.0.5 reject h=a2f4032ea45bf0cd compiler.err.proc.messager@17:1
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
