//! tests: J33060 lombok-record-component-position
//! processors: lombok
//! verdict: javac 27.0.1.1 accept h=598781c5138c28e3 compiler.warn.proc.messager@17:10 compiler.warn.proc.messager@17:10
// ===== file: lombok.config =====
lombok.nonNull.flagUsage = WARNING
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
//       ^^^^^^^^ J33060 lombok-record-component-position
