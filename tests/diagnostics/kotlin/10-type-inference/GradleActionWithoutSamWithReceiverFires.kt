//! verdict: kotlinc 2.4.20 reject h=70927f13a7574315 UNRESOLVED_REFERENCE@32:16
// Near-miss for #2795: without the sam-with-receiver plugin option, a Gradle
// Action lambda keeps its parameter as `it` rather than as the implicit receiver,
// so a bare `executable("a")` call reports K06004.
// ===== file: org/gradle/api/HasImplicitReceiver.java =====
package org.gradle.api;
import java.lang.annotation.*;
@Retention(RetentionPolicy.RUNTIME)
@Target(ElementType.TYPE)
public @interface HasImplicitReceiver {}
// ===== file: org/gradle/api/Action.java =====
package org.gradle.api;
@HasImplicitReceiver
public interface Action<T> {
    void execute(T t);
}
// ===== file: org/gradle/process/ExecSpec.java =====
package org.gradle.process;
public interface ExecSpec {
    void executable(String path);
}
// ===== file: org/gradle/process/ExecOperations.java =====
package org.gradle.process;
import org.gradle.api.Action;
public interface ExecOperations {
    void exec(Action<? super ExecSpec> action);
}
// ===== file: BuildLogic.kt =====
import org.gradle.process.ExecOperations

fun runExecWithoutPlugin(ops: ExecOperations) {
    ops.exec { executable("a") } //~ K06004
    ops.exec { it!!.executable("a") }
}
