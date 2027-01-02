//! tests: J33059 lombok-record-component-position
//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=93f2d95ea0caaa87 compiler.err.proc.messager@17:10
// ===== file: lombok.config =====
lombok.nonNull.flagUsage = ERROR
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/NonNull.java =====
package lombok;
public @interface NonNull {}
// ===== file: p/R.java =====
package p;
import lombok.NonNull;

record R(int count,
         @NonNull String value) {}
//       ^^^^^^^^ J33059 lombok-record-component-position
